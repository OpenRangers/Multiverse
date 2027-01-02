//! Задание правительства вида 2 «планетный квест» и прохождение текстового квеста на сервере: предложение, срок и награда, запуск на планете-цели, экран квеста для всех
//! игроков с голосованием, дни квеста, исход, сдача у выдавшей планеты.
//!
//! Внешние квесты и партия:
//! - сертификат внешнего квеста проверяет загрузчик по исходному файлу;
//! - квест скрипта идёт тем же экраном с голосованием; достижения
//!   и отметки «пройден» нет;
//!
//! За победу в нумерованном задании начисляется `QUEST`. Отношение после победы — прибавка заголовка с обаянием,
//! зажим 0…100, видимое < 20 — хранимое 20. Новости `GalaxyNews.Quest.*` идут игроку через `quest_news`.
//! Номера квестов у планет — из
//! сейва, у новой партии — раздача генератора. Сутки квеста — на месте `Days`: исполнитель там стоит ([`mv_tq::Game::pause_days`]), сервер отрабатывает сутки мира, деньги — обратно в
//! квест, и вызов продолжается. Тюремный квест — `prison.rs`.

use crate::ai::ranger::planet_relation;
use crate::ai::view::{
    FORBIDDEN_CONSTELLATION, OWNER_DOMINATORS, OWNER_PIRATES, SIDE_DOMINATORS, View,
};
use crate::econ::{OWNER_EMPTY, remap};
use crate::gov::Quest;
use crate::model::*;
use mv_tq::run::Action;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Суток мира на одном месте квеста, не больше.
const DAYS_MAX: u32 = 365;

/// Привязка ext_ к целой переменной: локальное имя заявки затеняет общее.
pub(crate) fn external_value<'a>(
    scripts: &'a mut mv_script::state::ScriptsState,
    script: Option<&ScriptQuest>,
    param: &str,
) -> Option<&'a mut i32> {
    let name = format!("GQuestVarExt_{}", param.strip_prefix("ext_")?);
    let local = script
        .and_then(|q| {
            scripts
                .scripts
                .get_mut(q.script)
                .filter(|s| s.file == q.file)
        })
        .and_then(|s| {
            s.init_vars
                .iter_mut()
                .chain(&mut s.turn_vars)
                .find(|v| v.name == name)
        });
    let var = local.or_else(|| scripts.globals.iter_mut().find(|v| v.name == name))?;
    match &mut var.value {
        mv_script::Value::Int(v) => Some(v),
        _ => None,
    }
}

fn external_start(
    scripts: &mut mv_script::state::ScriptsState,
    script: Option<&ScriptQuest>,
    q: &mut Arc<mv_tq::Quest>,
) -> BTreeMap<String, i32> {
    let mut values = BTreeMap::new();
    for p in q.params.iter().filter(|p| p.enabled) {
        if let Some(v) = external_value(scripts, script, &p.name) {
            *v = within(*v, p.min, p.max);
            values.insert(p.name.clone(), *v);
        }
    }
    // Стартовый диапазон обычного параметра перекрывает preset. Связанный параметр сохраняет значение мира.
    if q.params
        .iter()
        .any(|p| values.contains_key(&p.name) && !p.start.is_empty())
    {
        for p in &mut Arc::make_mut(q).params {
            if values.contains_key(&p.name) {
                p.start = Default::default();
            }
        }
    }
    values
}

/// Вид задания «планетный квест».
pub const PLANET_QUEST: u8 = 2;
/// Ответ «далее» в окне квеста.
pub const NEXT: i32 = -1;
/// Кнопка исхода (победа, провал, смерть).
pub const DONE: i32 = -2;
/// Предел вызовов исполнителя за одно действие (от зацикливания автопереходов).
const CALLS: u32 = 100_000;

/// Квест из `PlanetQuest.PlanetQuest.<номер>`: имя файла, модель, предмет-доказательство.
#[derive(Clone, Debug)]
pub struct TqEntry {
    pub name: String,
    pub quest: Arc<mv_tq::Quest>,
    /// `PlanetQuest.ItemForPlanetQuest.<номер>` (не `none`).
    pub item: Option<String>,
}

/// Исход квеста.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TqOutcome {
    Win,
    Fail,
    Death,
}

/// Ответ окна квеста: номер (`id` перехода, [`NEXT`], [`DONE`]), подпись, серый.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TqAnswer {
    pub id: i32,
    pub text: String,
    pub gray: bool,
}

/// Экран квеста: текст, картинка, строки параметров, ответы, исход.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TqScreen {
    pub text: String,
    pub image: Option<String>,
    pub params: Vec<String>,
    pub answers: Vec<TqAnswer>,
    pub outcome: Option<TqOutcome>,
    /// Музыка (категория `Music.<имя>`) и звуки (`Sound.<имя>`) событий последнего шага и счётчик шагов с ними:
    /// экран играет их один раз, когда сменился `cue` прохождения `run`.
    #[serde(default)]
    pub music: Option<String>,
    #[serde(default)]
    pub sounds: Vec<String>,
    #[serde(default)]
    pub cue: u32,
    /// Номер прохождения ([`World::tq_count`]): у нового прохождения `cue` — с начала.
    #[serde(default)]
    pub run: u32,
    /// Счётчик страниц прохождения, в том числе без музыки и звуков.
    #[serde(default)]
    pub page: u32,
}

impl TqScreen {
    /// Музыка и звуки шага из действий исполнителя. Экран без ответов ещё не показан —
    /// его музыка и звуки остаются.
    fn take_cue(&mut self, acts: &[Action]) {
        if !self.answers.is_empty() {
            self.music = None;
            self.sounds.clear();
        }
        let mut new = false;
        for a in acts {
            match a {
                Action::Music(m) => self.music = Some(m.clone()),
                Action::Sound(s) => self.sounds.push(s.clone()),
                _ => continue,
            }
            new = true;
        }
        if new {
            self.cue += 1;
        }
    }
}

/// Квест скрипта: скрипт заявки (номер и файл) и подписи кнопок исхода.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ScriptQuest {
    pub script: usize,
    pub file: String,
    pub win: String,
    pub loss: String,
}

/// Прохождение квеста партией. В сохранении — состояние и снимок мира, без файла квеста.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct TqRun {
    /// Имя квеста (файл) — для экрана.
    pub name: String,
    /// Квест скрипта: исход — его заявке, задания правительства не трогаются.
    pub script: Option<ScriptQuest>,
    /// Экран уже разослан (квест скрипта начинает мир — сервер узнаёт [`World::take_tq_new`]).
    announced: bool,
    /// Взявший задание: его деньги, исход, награда.
    pub owner: PlayerId,
    pub ship: ShipId,
    /// Планета-цель (где квест идёт) и выдавшая.
    pub planet: PlanetId,
    pub from: PlanetId,
    pub number: u32,
    /// У скрипта число может быть хэшем имени. Для старых прохождений без признака сохраняем прежнее поведение.
    #[serde(default)]
    script_numbered: bool,
    game: mv_tq::Game,
    rng: mv_tq::QuestRng,
    /// Общий генератор партии для равенства голосов.
    party: mv_core::Rng,
    pub screen: TqScreen,
    /// Что делает «далее»: вход в локацию, проход перехода, показ исхода.
    pending: Option<Action>,
    /// Голоса игроков: номер ответа.
    pub votes: BTreeMap<PlayerId, i32>,
    /// Деньги игрока на выходе не больше этого.
    pub(crate) money_cap: i64,
    /// Деньги игрока на входе: предел [`TqRun::money_cap`] — на то, что дал квест ([`TqRun::gained`]).
    #[serde(default)]
    money_start: i64,
    /// Кошелёк при последнем сведении с параметром «деньги»: в мир идёт только разница — казна общая, товарищи
    /// зарабатывают и тратят, пока идёт квест. `None` — старое сохранение: параметр и кошелёк равны.
    #[serde(default)]
    money_seen: Option<i64>,
    /// Сколько квест дал игроку с начала (траты — с минусом).
    #[serde(default)]
    gained: i64,
    /// Из них сверх предела [`TqRun::money_cap`]: в параметре квеста они есть, а в кошелёк не идут — общую казну тратят и
    /// товарищи, и на выходе снимать было бы нечего.
    #[serde(default)]
    held: i64,
    /// Дни квеста, которые сервер должен отработать полными сутками мира.
    pub days: u32,
    /// Мир до квеста. Новые квесты его не хранят: гибель в квесте — провал задания, а не возврат мира;
    /// поле — для прохождений из старых сохранений.
    snapshot: Option<Box<World>>,
    /// Сутки мира шли без участников квеста: сейв во время тюремного квеста —
    /// текущий мир, не мир до ареста (`away.rs`).
    #[serde(default)]
    pub(crate) others_played: bool,
    /// Участники квеста: квест держит сутки только их. `None` — все.
    #[serde(default)]
    pub(crate) members: Option<Vec<PlayerId>>,
    /// Подстановки экрана, уже раскрашенные.
    tags: Vec<(String, String)>,
    /// Дни тюремного квеста: мир стоит, а дата в его текстах идёт.
    #[serde(default)]
    inner_days: u32,
    /// Последние сутки события, прошедшие в мире: их номер. Деньги и `ext_…` взяты из мира посреди них, и следующий показ
    /// ещё со вчерашней датой. `None` — с последнего показа суток не было.
    #[serde(default)]
    day_seen: Option<u32>,
    /// Что с деньгами игрока сделали эти сутки после того, как квест их взял (код скриптов): показ параметров это затирает.
    #[serde(default)]
    unseen_money: i64,
    /// Тюремный квест: исход — выход из тюрьмы, дни мира не идут.
    pub prison: bool,
}

/// Зажим по пределам параметра из файла квеста: у модов минимум бывает больше максимума.
fn within(v: i32, min: i32, max: i32) -> i32 {
    v.max(min).min(max)
}

fn clr(s: &str) -> String {
    format!("<clr>{s}<clrEnd>")
}

impl TqRun {
    /// Квест начат и его экран ещё не разослан — забрать признак.
    pub(crate) fn take_new(&mut self) -> bool {
        !std::mem::replace(&mut self.announced, true)
    }

    /// Без снимка мира (тюремный квест: гибель начинает его заново, а не возвращает мир).
    pub(crate) fn drop_snapshot(&mut self) {
        self.snapshot = None;
    }

    fn money_param(&self) -> Option<usize> {
        self.game.q.params.iter().position(|p| p.enabled && p.money)
    }

    /// Кошелёк `wallet` — в параметр «деньги»; то, что квест уже изменил и ещё не отдал, остаётся в нём.
    fn money_in(&mut self, wallet: u32) {
        let Some(i) = self.money_param() else {
            return;
        };
        let max = i64::from(i32::MAX);
        let value = i64::from(self.game.values[i]);
        // Своё у квеста: ещё не отданное и то, что сверх предела.
        let own = value - self.money_seen.unwrap_or(value - self.held);
        let wallet = i64::from(wallet).min(max);
        self.game.values[i] = (wallet + own).clamp(0, max) as i32;
        self.money_seen = Some(wallet);
    }

    /// Что квест изменил с прошлого сведения — добавить к кошельку.
    fn money_out(&mut self, wallet: &mut u32) {
        let Some(i) = self.money_param() else {
            return;
        };
        let value = i64::from(self.game.values[i]);
        let delta = value - self.held - self.money_seen.unwrap_or(value - self.held);
        let unseen = std::mem::take(&mut self.unseen_money);
        self.gained += delta;
        let over = self.over_cap();
        let given = delta - (over - self.held);
        let sum = (i64::from(*wallet) + given - unseen).clamp(0, i64::from(u32::MAX));
        *wallet = sum as u32;
        self.held = over;
        self.money_seen = Some(value - over);
    }

    /// Сколько из данного квестом — сверх предела денег на выходе.
    fn over_cap(&self) -> i64 {
        (self.money_start + self.gained - self.money_cap).max(0)
    }

    /// Предел денег на выходе: лишнее из данного квестом — с кошелька, кроме того, что в него и не шло
    /// ([`TqRun::held`]). Заработок товарищей за время квеста и остальную казну не трогает.
    pub(crate) fn money_limit(&self, wallet: &mut u32) {
        let extra = (self.over_cap() - self.held).max(0);
        *wallet = (i64::from(*wallet) - extra).max(0) as u32;
    }

    /// Значение параметра квеста по номеру в списке.
    pub fn param(&self, i: usize) -> Option<i32> {
        self.game.values.get(i).copied()
    }
}

impl World {
    /// Мир, к которому вернётся партия при гибели в квесте. Для сохранения
    /// сервером порядка военных нужен и этот снимок, и текущий мир.
    pub fn quest_snapshot(&self) -> Option<&World> {
        self.tq_run.as_ref()?.snapshot.as_deref()
    }

    /// Восстановление сведений из шапки сохранения до подключения квеста.
    pub fn quest_snapshot_mut(&mut self) -> Option<&mut World> {
        self.tq_run.as_mut()?.snapshot.as_deref_mut()
    }

    /// Подложить квесты установки (`PlanetQuest.PlanetQuest`, `mv_tq::load::planet_quests`): номер, имя, квест,
    /// предмет-доказательство.
    pub fn attach_tq(&mut self, list: Vec<(u32, String, mv_tq::Quest, Option<String>)>) {
        let map = list
            .into_iter()
            .map(|(n, name, q, item)| {
                // В задании правительства номер хранится в u16, скрипты принимают полный u32.
                if u16::try_from(n).is_err() {
                    self.script_log.push(format!(
                        "квест «{name}»: номер {n} превышает 65535, правительство его не предложит"
                    ));
                }
                (
                    n,
                    TqEntry {
                        name,
                        quest: Arc::new(q),
                        item,
                    },
                )
            })
            .collect();
        self.tq = Arc::new(map);
    }

    /// Порог сложности квеста: `remap(T; 2 → 0, 7 → 71) + 30 · max(1, м)`.
    fn tq_difficulty_cap(&self) -> f64 {
        let t = f64::from(crate::shopdata::tech_level(self));
        let m = self.rules.balance.difficulty.event(self.ai.difficulty[5]);
        remap(
            t,
            self.rules.balance.authority.tech_min,
            self.rules.balance.authority.tech_max,
            0.0,
            self.rules.balance.authority.gain,
        ) + self.rules.balance.authority.base * f64::max(1.0, m)
    }

    /// Звезда годна для вида 2.
    fn tq_star_ok(&self, sid: ShipId, star: StarId) -> bool {
        let Some(st) = self.stars.get(&star) else {
            return false;
        };
        let c = st.ai.constellation;
        st.ai.quest_counts.dominators == 0
            && !st.ai.battle
            && st.ai.control[0] != SIDE_DOMINATORS
            && !st.ai.faction
            && c != FORBIDDEN_CONSTELLATION
            && self
                .ai
                .constellations
                .iter()
                .find(|x| x.id == c)
                .is_none_or(|x| self.constellation_open_for(Some(sid), x))
    }

    /// Заголовок квеста годен игроку `s` у планеты выдачи `from` для цели `to`.
    fn tq_header_ok(&self, s: &Ship, from: &Planet, to: &Planet, n: u32) -> bool {
        let Some(e) = self.tq.get(&n) else {
            return false;
        };
        let q = &e.quest;
        let bit = |r: i32| u8::try_from(r).ok().filter(|r| *r < 8).map(|r| 1u8 << r);
        let customer = bit(from.race).is_some_and(|b| q.races & b != 0);
        let owners = q.target_owners;
        let target = if owners == 0 {
            to.owner == from.owner
        } else if to.owner == OWNER_EMPTY {
            owners & 0x40 != 0
        } else {
            bit(to.owner).is_some_and(|b| owners & b != 0)
        };
        let career = match crate::gov::main_career(s) {
            "Trader" => 1u8,
            "Pirate" => 2,
            _ => 4,
        };
        let fresh = !s
            .ai
            .old_quests
            .iter()
            .any(|o| o.kind == PLANET_QUEST && u32::from(o.number) == n);
        customer
            && target
            && fresh
            && q.careers & career != 0
            && bit(s.race).is_some_and(|b| q.player_races & b != 0)
            && f64::from(q.difficulty) < self.tq_difficulty_cap()
    }

    /// Планета — цель невыполненного планетного квеста у игрока партии, кроме корабля `sid`.
    fn tq_target_taken(&self, sid: ShipId, planet: PlanetId) -> bool {
        self.ships
            .values()
            .filter(|s| s.id != sid && self.party_ship(s.id))
            .flat_map(|s| &s.ai.quests)
            .any(|q| q.kind == PLANET_QUEST && !q.done && q.target == planet)
    }

    /// Предложение вида 2: звёзды от звезды выдачи с 11-й, первая годная планета с номером квеста. Цель задания
    /// другого игрока не годится: квест планеты проходят один раз.
    pub(crate) fn tq_offer(&self, v: &View, s: &Ship, from: &Planet) -> Option<crate::gov::Offer> {
        let list = v.stars_by_dist(from.star);
        for &star in list.iter().skip(10) {
            if !self.tq_star_ok(s.id, star) {
                continue;
            }
            let Some(st) = self.stars.get(&star) else {
                continue;
            };
            for pid in &st.planets {
                let Some(p) = self.planets.get(pid) else {
                    continue;
                };
                let Some(n) = p.ai.text_quest else {
                    continue;
                };
                let Ok(number) = u16::try_from(n) else {
                    continue;
                };
                if p.no_landing
                    || p.owner == OWNER_DOMINATORS
                    || planet_relation(v, p, s) < self.rules.balance.authority.min_relation
                    || !self.tq_header_ok(s, from, p, n)
                    || self.tq_target_taken(s.id, *pid)
                {
                    continue;
                }
                let dist = v.dist_round(from.star, star);
                return Some(self.tq_quest_offer(s, from, p, number, star, dist));
            }
        }
        None
    }

    /// Показанный планетный квест ещё можно взять ([`World::offer_held`]).
    pub(crate) fn tq_offer_alive(&self, v: &View, s: &Ship, from: &Planet, q: &Quest) -> bool {
        self.planets.get(&q.target).is_some_and(|p| {
            p.ai.text_quest == Some(u32::from(q.number))
                && !p.no_landing
                && p.owner != OWNER_DOMINATORS
                && self.tq_star_ok(s.id, p.star)
                && planet_relation(v, p, s) >= self.rules.balance.authority.min_relation
                && self.tq_header_ok(s, from, p, u32::from(q.number))
                && !self.tq_target_taken(s.id, p.id)
        })
    }

    /// Срок и награда вида 2.
    fn tq_certificate(&self, q: &mv_tq::Quest) -> Option<bool> {
        q.certificate.or_else(|| {
            self.cfg_lang
                .block("PlanetQuest.PlanetQuestLic")
                .map(|_| false)
        })
    }

    /// Квест, который запустит задание `q` на своей планете: номер у планеты, а снял его товарищ — номер из задания.
    /// `None` — владелец задания квест уже прошёл.
    pub fn tq_number(&self, q: &Quest) -> Option<u32> {
        (self.planets.get(&q.target)?.ai.text_quest).or(q.open.then_some(u32::from(q.number)))
    }

    /// Запуск использует задание самой планеты, как и tq_start.
    pub fn tq_warn_certificate(&self, q: &Quest) -> bool {
        self.tq_number(q).is_some_and(|n| {
            n >= 10_000
                && self
                    .tq
                    .get(&n)
                    .is_none_or(|e| self.tq_certificate(&e.quest) != Some(true))
        })
    }

    pub(crate) fn tq_description(&self, n: u32, q: &mv_tq::Quest) -> String {
        let mut text = q.description.clone();
        if n >= 10_000
            && self.tq_certificate(q) != Some(true)
            && let Some(warning) = self.ai.texts.get("FormGov.QuestCertificate.NotCertificate")
        {
            text.push_str("<br><br>");
            text.push_str(warning);
        }
        text
    }

    fn tq_quest_offer(
        &self,
        s: &Ship,
        from: &Planet,
        to: &Planet,
        number: u16,
        star: StarId,
        dist: i64,
    ) -> crate::gov::Offer {
        let n = u32::from(number);
        let e = &self.tq[&n];
        let mut d = self.rules.balance.quests.quest_days
            * (dist / self.rules.balance.quests.quest_distance + 1) as f64;
        if !e.quest.immediate {
            d *= self.rules.balance.quests.quest_return;
        }
        d += self.rules.balance.quests.quest_base;
        if s.gear.full_effect(24) {
            d = (d * self.rules.balance.quests.health_term).round_ties_even();
        }
        let deadline = i64::from(self.day)
            + (d / self.rules.balance.difficulty.term(self.ai.difficulty[5])).round_ties_even()
                as i64;
        let m = remap(
            f64::from(e.quest.difficulty),
            self.rules.balance.authority.hard,
            100.0,
            1.0,
            self.rules.balance.quests.quest_hard,
        );
        let q = Quest {
            kind: PLANET_QUEST,
            number,
            deadline: deadline as i32,
            planet: from.id,
            target: to.id,
            text: self.tq_description(n, &e.quest),
            taken: self.day,
            ..Quest::default()
        };
        self.kind_offer(s, from, q, m, star, dist)
    }

    /// Запуск квеста: корабль игрока на планете с номером квеста и заданием вида 2 с этой целью.
    pub(crate) fn tq_start(&mut self, player: PlayerId, sid: ShipId) -> Result<(), crate::Reject> {
        use crate::Reject;
        if self.tq_run.is_some() || self.tq_waiting(player) {
            return Err(Reject::QuestBusy);
        }
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let pid = s.planet.ok_or(Reject::NotLanded)?;
        if !self.planets.contains_key(&pid) {
            return Err(Reject::NoPlanet);
        }
        let quest =
            s.ai.quests
                .iter()
                .find(|q| q.kind == PLANET_QUEST && q.target == pid && !q.done)
                .cloned()
                .ok_or(Reject::NoQuest)?;
        let n = self.tq_number(&quest).ok_or(Reject::NoQuest)?;
        let e = self.tq.get(&n).cloned().ok_or(Reject::NoQuest)?;
        let money = i64::from(s.ai.money);
        let tags = self.tq_tags(s, &quest);
        let cert = self.tq_certificate(&e.quest);
        let cap = if n >= 10_000 && cert != Some(false) {
            self.galaxy_money(crate::money::Size::Big, 2)
        } else {
            self.rules.balance.authority.allowance
        };
        // Перед квестом — автосейв: код `OnSave` скриптов и копия мира.
        if !self.autosave_before(player, false) {
            self.scripts_on_save();
        }
        let mut rng = mv_tq::QuestRng::for_quest(self.seed, player, n, quest.taken);
        let reward = quest.reward;
        let mut quest_file = Arc::clone(&e.quest);
        let vars = self.with_own(sid, |w| {
            external_start(&mut w.ai.scripts, None, &mut quest_file)
        });
        let game = mv_tq::Game::start_paused(quest_file, money, CALLS, &mut rng, &|p| {
            (p.name.trim() == "GRewardMoney")
                .then_some(reward)
                .or_else(|| vars.get(&p.name).copied())
        })
        .ok_or(Reject::NoQuest)?;
        if n >= 10_000 && cert != Some(true) {
            self.ai.protection.flags[0] = true;
        }
        let party = mv_core::Rng::new(self.seed).derive(n).derive(self.day);
        self.tq_run = Some(Box::new(TqRun {
            name: e.name.clone(),
            script: None,
            script_numbered: false,
            announced: true,
            owner: player,
            ship: sid,
            planet: pid,
            from: quest.planet,
            number: n,
            game,
            rng,
            party,
            screen: self.tq_new_screen(),
            pending: None,
            votes: BTreeMap::new(),
            money_cap: money + cap,
            money_start: money,
            money_seen: Some(money.min(i64::from(i32::MAX))),
            gained: 0,
            held: 0,
            days: 0,
            snapshot: None,
            others_played: false,
            members: None,
            tags,
            inner_days: 0,
            day_seen: None,
            unseen_money: 0,
            prison: false,
        }));
        self.script_log
            .push(format!("квест {} «{}»: старт у игрока {player}", n, e.name));
        self.tq_screen();
        Ok(())
    }

    /// Пустой экран нового прохождения — со следующим номером.
    fn tq_new_screen(&mut self) -> TqScreen {
        self.tq_count = self.tq_count.wrapping_add(1);
        TqScreen {
            run: self.tq_count,
            ..TqScreen::default()
        }
    }

    /// Квест скрипта по заявке: имя из цифр — номер, иначе ключ-имя блока; игрок —
    /// игрок скриптов. `false` — квеста нет (заявке — итог 3). Автосейв перед квестом — у разбора заявок: заявка в нём
    /// ещё стоит.
    pub(crate) fn tq_start_script(&mut self, q: ScriptQuest, name: &str) -> bool {
        let Some(sid) = crate::scripts::script_player(self) else {
            return false;
        };
        let Some(player) = self
            .players
            .iter()
            .find(|(_, p)| p.ship == sid)
            .map(|(&id, _)| id)
        else {
            return false;
        };
        self.tq_start_inner(player, sid, name, Some(q), None, false, &[])
    }

    /// Квест по имени: имя из цифр — номер, иначе ключ-имя блока;
    /// заголовок — звезда и планета игрока, дата и награда пусто, рейнджер — имя игрока. Тюрьма: предел денег на выходе —
    /// деньги на входе `+ 50 000`, дни мира не идут. Экран рассылает сервер ([`World::take_tq_new`]). `false` — квеста
    /// нет. `snapshot` — мир до квеста (только старые сохранения), `force` — подмена параметров старта (`mv_tq::Game::start_forced`):
    /// тюремный квест.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn tq_start_inner(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        name: &str,
        q: Option<ScriptQuest>,
        snapshot: Option<World>,
        prison: bool,
        force: &[(usize, i32)],
    ) -> bool {
        let number = name.trim().parse::<u32>();
        let entry = match number {
            Ok(n) => self.tq.get(&n).cloned().map(|e| (n, e)),
            Err(_) => self
                .tq_named
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name.trim()))
                .map(|(k, e)| {
                    (
                        k.bytes()
                            .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))),
                        e.clone(),
                    )
                }),
        };
        let (Some((n, e)), Some(s)) = (entry, self.ships.get(&sid)) else {
            self.script_log.push(format!(
                "квест скрипта «{name}»: нет в PlanetQuest.PlanetQuest — итог 3"
            ));
            return false;
        };
        // Заголовок: звезда и планета игрока, дата и награда — пусто, рейнджер — имя игрока.
        let star = self
            .stars
            .get(&s.star)
            .map_or_else(String::new, |st| st.name.clone());
        let planet = s
            .planet
            .and_then(|p| self.planets.get(&p))
            .map_or_else(String::new, |p| p.name.clone());
        let tags: Vec<(String, String)> = [
            ("<ToStar>", star.clone()),
            ("<ToPlanet>", planet.clone()),
            ("<FromStar>", star),
            ("<FromPlanet>", planet),
            ("<Date>", String::new()),
            ("<Money>", String::new()),
            ("<Ranger>", s.name.clone()),
            ("<CurDate>", self.date_text(i64::from(self.day))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), clr(&v)))
        .collect();
        let money = i64::from(s.ai.money);
        let pid = s.planet.unwrap_or(0);
        let mut rng = mv_tq::QuestRng::for_quest(self.seed, player, n, self.day);
        // Сутки мира идут на месте `Days` — исполнитель там останавливается; у тюрьмы дни мир не двигают.
        let start = if prison {
            mv_tq::Game::start_with
        } else {
            mv_tq::Game::start_paused
        };
        let mut quest_file = Arc::clone(&e.quest);
        // У тюрьмы — тоже.
        let vars = self.with_own(sid, |w| {
            external_start(&mut w.ai.scripts, q.as_ref(), &mut quest_file)
        });
        let game = if force.is_empty() {
            start(quest_file, money, CALLS, &mut rng, &|p| {
                vars.get(&p.name).copied()
            })
        } else {
            let mut all: Vec<(usize, i32)> = (quest_file.params.iter().enumerate())
                .filter_map(|(k, p)| Some((k, *vars.get(&p.name)?)))
                .filter(|(k, _)| force.iter().all(|f| f.0 != *k))
                .collect();
            all.extend_from_slice(force);
            mv_tq::Game::start_forced(quest_file, money, CALLS, &mut rng, &all)
        };
        let Some(game) = game else {
            return false;
        };
        let party = mv_core::Rng::new(self.seed).derive(n).derive(self.day);
        self.script_log.push(format!(
            "квест {} «{}» ({}): старт у игрока {player}",
            if prison {
                "тюрьмы"
            } else {
                "скрипта"
            },
            name,
            e.name
        ));
        self.tq_run = Some(Box::new(TqRun {
            name: e.name.clone(),
            script: q,
            script_numbered: number.is_ok(),
            announced: false,
            owner: player,
            ship: sid,
            planet: pid,
            from: 0,
            number: n,
            game,
            rng,
            party,
            screen: self.tq_new_screen(),
            pending: None,
            votes: BTreeMap::new(),
            money_cap: if prison {
                money + self.rules.balance.authority.allowance
            } else {
                self.rules.balance.authority.limit
            },
            money_start: money,
            money_seen: Some(money.min(i64::from(i32::MAX))),
            gained: 0,
            held: 0,
            days: 0,
            snapshot: snapshot.map(Box::new),
            others_played: false,
            members: None,
            tags,
            inner_days: 0,
            day_seen: None,
            unseen_money: 0,
            prison,
        }));
        self.tq_screen();
        true
    }

    /// Квест скрипта начат и его экран ещё не разослан — забрать признак (сервер рассылает экран).
    pub fn take_tq_new(&mut self) -> bool {
        if self.tq_run.as_ref().is_some_and(|r| r.prison) {
            return false;
        }
        self.tq_run
            .as_mut()
            .is_some_and(|r| !std::mem::replace(&mut r.announced, true))
    }

    /// Подложить квесты скриптов (`mv_tq::load::script_quests`): ключ-имя, имя файла, квест.
    pub fn attach_tq_named(&mut self, list: Vec<(String, String, mv_tq::Quest)>) {
        self.tq_named = Arc::new(
            list.into_iter()
                .map(|(k, name, q)| {
                    (
                        k,
                        TqEntry {
                            name,
                            quest: Arc::new(q),
                            item: None,
                        },
                    )
                })
                .collect(),
        );
    }

    /// Подстановки экрана для задания `q` игрока `s`, цветом выделения.
    fn tq_tags(&self, s: &Ship, q: &Quest) -> Vec<(String, String)> {
        let planet = |id: PlanetId| self.planets.get(&id);
        let star_of = |id: PlanetId| {
            planet(id)
                .and_then(|p| self.stars.get(&p.star))
                .map_or_else(String::new, |st| st.name.clone())
        };
        let name_of = |id: PlanetId| planet(id).map_or_else(String::new, |p| p.name.clone());
        [
            ("<ToStar>", star_of(q.target)),
            ("<ToPlanet>", name_of(q.target)),
            ("<FromStar>", star_of(q.planet)),
            ("<FromPlanet>", name_of(q.planet)),
            ("<Date>", self.date_text(i64::from(q.deadline))),
            ("<Money>", q.reward.to_string()),
            ("<Ranger>", s.name.clone()),
            ("<CurDate>", self.date_text(i64::from(self.day))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), clr(&v)))
        .collect()
    }

    /// Метка текста связанного параметра.
    pub(crate) fn external_tag(name: &str, value: i32) -> Option<(String, String)> {
        Some((
            format!("<txt_{}>", name.strip_prefix("ext_")?),
            clr(&value.to_string()),
        ))
    }

    fn tq_subst(tags: &[(String, String)], text: &str) -> String {
        let mut s = text.to_string();
        for (k, v) in tags {
            s = s.replace(k.as_str(), v);
        }
        if s.contains('<') {
            s = s.replace("<br>", "\r\n").replace("<ll>", "\r\n\r\n");
        }
        s.replace(&format!("\r\n{}", " ".repeat(10)), "\r\n")
    }

    /// Собрать экран из действий исполнителя; деньги игрока — по параметру «деньги» при каждом показе параметров.
    fn tq_screen(&mut self) {
        let Some(mut run) = self.tq_run.take() else {
            return;
        };
        let acts = run.game.take();
        let mut tags = run.tags.clone();
        let shown = run.game.is_paused() || acts.iter().any(|a| matches!(a, Action::Params(_)));
        self.with_own(run.ship, |w| {
            for (p, value) in run
                .game
                .q
                .params
                .iter()
                .zip(&run.game.values)
                .filter(|(p, _)| p.enabled)
            {
                let Some(v) = external_value(&mut w.ai.scripts, run.script.as_ref(), &p.name)
                else {
                    continue;
                };
                if shown {
                    *v = within(*value, p.min, p.max);
                }
                tags.extend(Self::external_tag(&p.name, *v));
            }
        });
        // `<CurDate>` — дата на миг показа; сразу после суток события она ещё вчерашняя, со следующего показа верная.
        let today = i64::from(run.day_seen.take().unwrap_or(self.day));
        let set_date = |w: &World, tags: &mut Vec<(String, String)>, inner: u32| {
            let date = clr(&w.date_text(today + i64::from(inner)));
            if let Some(t) = tags.iter_mut().find(|t| t.0 == "<CurDate>") {
                t.1 = date;
            }
        };
        set_date(self, &mut tags, run.inner_days);
        let mut answers = Vec::new();
        let mut outcome = None;
        run.pending = None;
        run.screen.take_cue(&acts);
        for a in acts {
            match a {
                Action::Days(d) if d > 0 && run.prison => {
                    run.inner_days += d as u32;
                    set_date(self, &mut tags, run.inner_days - 1);
                }
                Action::Text(t) => run.screen.text = Self::tq_subst(&tags, &t),
                Action::Image(i) => run.screen.image = Some(i),
                Action::Params(p) => {
                    run.screen.params = Self::tq_subst(&tags, &p)
                        .split("\r\n")
                        .map(str::to_string)
                        .collect();
                    if let Some(s) = self.ships.get_mut(&run.ship) {
                        run.money_out(&mut s.ai.money);
                    }
                }
                // Тюремный квест сутки мира не двигает: срок идёт только внутри квеста.
                Action::Days(d) if d > 0 && !run.prison => run.days += d as u32,
                Action::Choice { label, id } => answers.push(TqAnswer {
                    id,
                    text: Self::tq_subst(&tags, label.trim_start_matches(['-', ' '])),
                    gray: false,
                }),
                Action::Gray { label } => answers.push(TqAnswer {
                    id: 0,
                    text: Self::tq_subst(&tags, label.trim_start_matches(['-', ' '])),
                    gray: true,
                }),
                a @ (Action::NextLocation(_) | Action::NextTransition(_) | Action::NextOutcome) => {
                    run.pending = Some(a);
                }
                Action::Win => outcome = Some(TqOutcome::Win),
                Action::Fail => outcome = Some(TqOutcome::Fail),
                // Гибель в квесте — провал задания: мир назад не откатывается
                // — в партии сутки могли идти без участников квеста, и никто своё не теряет.
                // У тюремного квеста гибель — квест заново с тем же сроком.
                Action::Death => {
                    outcome = Some(if run.prison {
                        TqOutcome::Death
                    } else {
                        TqOutcome::Fail
                    })
                }
                _ => {}
            }
        }
        if run.game.is_paused() {
            // Сутки мира на месте `Days`: деньги квеста — в мир до суток; экран достроится после них
            // ([`World::tq_after_days`]).
            if let Some(s) = self.ships.get_mut(&run.ship) {
                run.money_out(&mut s.ai.money);
            }
            // Пока сутки не отработаны, голосовать не за что.
            run.screen.answers.clear();
            run.votes.clear();
            self.tq_run = Some(run);
            return;
        }
        let texts = std::sync::Arc::clone(&self.ai.texts);
        let key = |k: &str| {
            let key = format!("Planet.NotCivil.QuestPlay.{k}");
            texts.get(&key).cloned().unwrap_or(key)
        };
        if let Some(o) = outcome {
            // Тюрьма: кнопки исхода — `MsgSuccessPrison` / `MsgFailPrison`.
            let k = match (o, run.prison) {
                (TqOutcome::Win, true) => "MsgSuccessPrison",
                (TqOutcome::Fail, true) => "MsgFailPrison",
                (TqOutcome::Win, false) => "MsgSuccess",
                (TqOutcome::Fail, false) => "MsgFail",
                (TqOutcome::Death, _) => "MsgDeath",
            };
            // Квест скрипта: подписи победы и поражения заявки — ` - ` + текст.
            let own = run.script.as_ref().and_then(|q| match o {
                TqOutcome::Win => Some(q.win.as_str()),
                TqOutcome::Fail => Some(q.loss.as_str()),
                TqOutcome::Death => None,
            });
            answers = vec![TqAnswer {
                id: DONE,
                text: match own.filter(|t| !t.is_empty()) {
                    Some(t) => format!(" - {t}"),
                    None => key(k),
                },
                gray: false,
            }];
        } else if run.pending.is_some() {
            answers = vec![TqAnswer {
                id: NEXT,
                text: key("MsgContinue"),
                gray: false,
            }];
        } else if run.game.stuck || answers.iter().all(|a| a.gray) {
            // Тупик квеста — провал.
            self.script_log
                .push(format!("квест {}: тупик — провал", run.number));
            outcome = Some(TqOutcome::Fail);
            answers = vec![TqAnswer {
                id: DONE,
                text: key("MsgFail"),
                gray: false,
            }];
        }
        run.screen.page = run.screen.page.wrapping_add(1);
        run.screen.answers = answers;
        run.screen.outcome = outcome;
        run.votes.clear();
        self.tq_run = Some(run);
    }

    /// Голос игрока за ответ `id`: только за доступный ответ текущего экрана.
    pub(crate) fn tq_vote(&mut self, player: PlayerId, id: i32) -> Result<(), crate::Reject> {
        // Участие в квесте: голосуют только участники.
        if self.tq_run.is_some() && !self.tq_holds(player) {
            return Err(crate::Reject::QuestNotMember);
        }
        let run = self.tq_run.as_mut().ok_or(crate::Reject::NoTalk)?;
        if !run.screen.answers.iter().any(|a| a.id == id && !a.gray) {
            return Err(crate::Reject::NoAnswer);
        }
        run.votes.insert(player, id);
        Ok(())
    }

    /// Чит лонгплея: идущий квест — сразу победой, как если бы его прошли.
    pub fn tq_cheat_win(&mut self) {
        if self.tq_run.is_some() {
            self.tq_finish(TqOutcome::Win);
        }
        // Тюремные квесты севших — тоже.
        let jailed: Vec<PlayerId> = self.prison_runs.keys().copied().collect();
        for p in jailed {
            self.with_prison(p, |w| w.tq_finish(TqOutcome::Win));
        }
    }

    /// Квест ждёт голосов: пока он открыт, обычный день не считается.
    pub fn tq_active(&self) -> bool {
        self.tq_run.is_some()
    }

    /// Квест стоит на месте «прошло дней»: ответов на экране нет, дальше ведут сутки мира и [`World::tq_after_days`].
    pub fn tq_paused(&self) -> bool {
        self.tq_run.as_ref().is_some_and(|r| r.game.is_paused())
    }

    /// Дни квеста, которые нужно отработать полными сутками мира (сервер), — забрать.
    pub fn tq_take_days(&mut self) -> u32 {
        self.tq_run
            .as_mut()
            // Число приходит и из присланного файла, а отрабатываются дни одним ходом.
            .map_or(0, |r| std::mem::take(&mut r.days).min(DAYS_MAX))
    }

    /// Сутки события, посреди которых квест стоит: сутки звезды игрока прошли, остальная галактика и код суток скриптов —
    /// нет. Квест берёт из мира деньги и `ext_…` здесь и того, что скрипты сделают в последние сутки, не увидит.
    pub(crate) fn tq_day(&mut self) {
        let Some(mut run) = self.tq_run.take() else {
            return;
        };
        if !run.prison && run.game.is_paused() {
            run.unseen_money = 0;
            self.tq_read(&mut run);
            run.day_seen = Some(self.day);
        }
        self.tq_run = Some(run);
    }

    /// Конец тех же суток, код суток скриптов прошёл: на сколько он изменил деньги игрока.
    pub(crate) fn tq_day_scripts(&mut self) {
        if let Some(run) = (self.tq_run.as_mut()).filter(|r| r.day_seen == Some(self.day))
            && run.money_param().is_some()
            && let Some(s) = self.ships.get(&run.ship)
            && let Some(seen) = run.money_seen
        {
            run.unseen_money = i64::from(s.ai.money.min(i32::MAX as u32)) - seen;
        }
    }

    /// После суток мира исполнитель продолжает вызов с места `Days`; новые дни — снова серверу. Суток в мире не было (дни прошли только внутри квеста) — деньги и
    /// `ext_…` берутся здесь.
    pub fn tq_after_days(&mut self) {
        let Some(mut run) = self.tq_run.take() else {
            return;
        };
        if run.day_seen.is_none() {
            self.tq_read(&mut run);
        }
        let paused = run.game.is_paused();
        if paused {
            run.game.resume(&mut run.rng);
        }
        self.tq_run = Some(run);
        if paused {
            self.tq_screen();
            self.settle_accounts();
        }
    }

    /// Деньги игрока и `ext_…` — из мира в квест.
    fn tq_read(&mut self, run: &mut TqRun) {
        if let Some(s) = self.ships.get(&run.ship) {
            run.money_in(s.ai.money);
        }
        self.with_own(run.ship, |w| {
            for (p, value) in run
                .game
                .q
                .params
                .iter()
                .zip(&mut run.game.values)
                .filter(|(p, _)| p.enabled)
            {
                if let Some(v) = external_value(&mut w.ai.scripts, run.script.as_ref(), &p.name) {
                    *value = within(*v, p.min, p.max);
                    *v = *value;
                }
            }
        });
    }

    /// Подсчёт голосов: решают все игроки в сети `online`; большинство, при равенстве — случайный из лидеров
    /// общим генератором партии. `true` — ответ применён.
    pub fn tq_resolve(&mut self, online: &[PlayerId]) -> bool {
        self.tq_resolve_by(online, false)
    }

    /// [`World::tq_resolve`] с правилом утверждения ответа: `majority` — не дожидаясь всех, как только у
    /// варианта голосов больше, чем у любого другого вместе со всеми, кто ещё не голосовал (его уже не догнать и не
    /// сравнять); иначе — когда проголосовали все.
    pub fn tq_resolve_by(&mut self, online: &[PlayerId], majority: bool) -> bool {
        let Some(run) = self.tq_run.as_mut() else {
            return false;
        };
        let voters: Vec<PlayerId> = online
            .iter()
            .copied()
            .filter(|p| self.players.contains_key(p))
            .collect();
        if voters.is_empty() {
            return false;
        }
        let mut count: BTreeMap<i32, usize> = BTreeMap::new();
        for p in &voters {
            if let Some(v) = run.votes.get(p) {
                *count.entry(*v).or_default() += 1;
            }
        }
        let cast: usize = count.values().sum();
        if cast < voters.len() {
            let mut c: Vec<usize> = count.values().copied().collect();
            c.sort_unstable_by(|a, b| b.cmp(a));
            let (first, second) = (
                c.first().copied().unwrap_or(0),
                c.get(1).copied().unwrap_or(0),
            );
            if !majority || first <= second + (voters.len() - cast) {
                return false;
            }
        }
        let top = count.values().copied().max().unwrap_or(0);
        // Лидеры — в порядке ответов на экране.
        let leaders: Vec<i32> = run
            .screen
            .answers
            .iter()
            .map(|a| a.id)
            .filter(|id| count.get(id) == Some(&top))
            .collect();
        let pick = if leaders.len() > 1 {
            leaders[run.party.below(leaders.len() as u32) as usize]
        } else {
            leaders[0]
        };
        self.tq_apply(pick);
        // Деньги квеста — в казну сразу: товарищ до своей следующей команды тратил бы то, чего уже нет.
        self.settle_accounts();
        true
    }

    /// Применить выбранный ответ.
    fn tq_apply(&mut self, id: i32) {
        let Some(run) = self.tq_run.as_mut() else {
            return;
        };
        if id == DONE {
            let o = run.screen.outcome.unwrap_or(TqOutcome::Fail);
            self.tq_finish(o);
            return;
        }
        // Пока игрок думал, казну могли пополнить или потратить товарищи.
        if let Some(s) = self.ships.get(&run.ship) {
            run.money_in(s.ai.money);
        }
        let r = &mut run.rng;
        match (id, run.pending.take()) {
            (NEXT, Some(Action::NextLocation(l))) => run.game.enter(l, r),
            (NEXT, Some(Action::NextTransition(t))) => run.game.pass(t, r),
            (NEXT, Some(_)) => run.game.outcome(r),
            (t, _) => run.game.pass(t, r),
        }
        self.tq_screen();
    }

    /// Исход: победа, провал, смерть; деньги игрока — не выше предела; квест закрывается проходом по заданиям
    /// игрока ([`World::quest_pass`]).
    fn tq_finish(&mut self, o: TqOutcome) {
        let Some(run) = self.tq_run.take() else {
            return;
        };
        // Гибель в тюрьме: квест заново с оставшимся сроком, по правилам хоста — штраф залогом.
        if o == TqOutcome::Death && run.prison {
            let days = run
                .game
                .values
                .get(crate::prison_run::PRISON_SENTENCE)
                .copied()
                .unwrap_or(1);
            self.prison_restart(run.owner, run.ship, run.planet, days);
            return;
        }
        if o == TqOutcome::Death {
            // Прежнее правило: гибель — мир до квеста. Квест гибель больше не даёт (провал, см.
            // разбор действий), ветка — для исхода, записанного в старом сохранении.
            if let Some(snap) = run.snapshot {
                let keep_tq = Arc::clone(&self.tq);
                let keep_named = Arc::clone(&self.tq_named);
                let autosave = std::mem::take(&mut self.autosave);
                *self = *snap;
                self.autosave = autosave;
                self.tq = keep_tq;
                self.tq_named = keep_named;
                self.scripts_on_load();
                self.script_log
                    .push(format!("квест {}: смерть — мир до квеста", run.number));
            }
            // У тюрьмы — тоже.
            if run.script.is_some() || run.prison {
                self.script_requests.clear();
            }
            return;
        }
        // Тюрьма: деньги — не выше предела, затем выход; заданий и квестов планеты не трогает.
        if run.prison {
            if let Some(s) = self.ships.get_mut(&run.ship) {
                run.money_limit(&mut s.ai.money);
            }
            if o == TqOutcome::Win {
                self.prison_win(run.owner, run.ship, run.planet);
            } else {
                self.prison_escape(run.owner, run.ship, run.planet);
            }
            self.quest_pass(run.ship, run.planet);
            return;
        }
        // Квест скрипта: заданий не трогает; итог — заявке (2 победа, 3 поражение), затем следующие заявки.
        if let Some(q) = &run.script {
            if let Some(s) = self.ships.get_mut(&run.ship) {
                run.money_limit(&mut s.ai.money);
            }
            if o == TqOutcome::Win
                && run.script_numbered
                && self
                    .ships
                    .get(&run.ship)
                    .is_some_and(|s| !matches!(s.ai.pirate_rank, 4 | 6))
            {
                self.tq_credit(&run);
            }
            self.quest_pass(run.ship, run.planet);
            let r = if o == TqOutcome::Win { 2 } else { 3 };
            self.script_log
                .push(format!("квест скрипта {}: итог {r}", run.name));
            let old = self.script_speaker.replace(run.ship);
            self.settle_request(q.script, &q.file, "GQuestStatus", r);
            self.script_speaker = old;
            self.script_requests();
            return;
        }
        if let Some(s) = self.ships.get_mut(&run.ship) {
            run.money_limit(&mut s.ai.money);
        }
        // Номер с планеты снят — задания, взятые товарищами раньше, хранят свой: каждый проходит квест один раз.
        let first =
            (self.planets.get_mut(&run.planet)).is_some_and(|p| p.ai.text_quest.take().is_some());
        let crew: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        for id in crew {
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            for q in (s.ai.quests.iter_mut())
                .filter(|q| q.kind == PLANET_QUEST && !q.done && q.target == run.planet)
            {
                q.open = id != run.ship && (first || q.open);
            }
        }
        let qi = self.ships.get(&run.ship).and_then(|s| {
            s.ai.quests
                .iter()
                .position(|q| q.kind == PLANET_QUEST && q.target == run.planet)
        });
        match o {
            TqOutcome::Win => self.tq_win(&run, qi),
            _ => {
                if let Some(i) = qi
                    && let Some(q) = self.ships.get_mut(&run.ship).map(|s| s.ai.quests.remove(i))
                {
                    // Проигрыш отношений не меняет и медали не даёт — только провал по сроку: сообщение
                    // вида 5, новость (`<FromPlanet>` — заказчик, `<ToPlanet>` — планета квеста, `<Relation>` — текущее
                    // отношение заказчика), старый список.
                    self.quest_message(run.ship, &q, 5);
                    let (from, to) = (self.planet_name(q.planet), self.planet_name(q.target));
                    let relation = self.relation_word(q.planet, run.ship);
                    let me = self
                        .ships
                        .get(&run.ship)
                        .map(|s| s.name.clone())
                        .unwrap_or_default();
                    self.quest_news(
                        run.ship,
                        "GalaxyNews.Quest.Failure.PlanetaryQuest",
                        &[
                            ("FromPlanet", from),
                            ("ToPlanet", to),
                            ("Relation", relation),
                            ("Player", me),
                        ],
                    );
                    self.archive_failed(run.ship, &q);
                }
                self.script_log.push(format!(
                    "GalaxyNews.Quest.Failure.PlanetaryQuest: квест {} провален",
                    run.number
                ));
            }
        }
        self.quest_pass(run.ship, run.planet);
    }

    /// Победа: «выполнено» при «засчитать сразу», предмет-доказательство в трюм, отношение планеты-цели.
    fn tq_win(&mut self, run: &TqRun, qi: Option<usize>) {
        let e = self.tq.get(&run.number).cloned();
        let immediate = e.as_ref().is_some_and(|e| e.quest.immediate);
        if let Some(i) = qi
            && let Some(s) = self.ships.get_mut(&run.ship)
            && immediate
        {
            s.ai.quests[i].done = true;
        }
        if immediate {
            // Новость «выполнено»: `<Player>`, `<FromPlanet>` — заказчик, `<ToPlanet>` — планета квеста.
            let (from, to) = (self.planet_name(run.from), self.planet_name(run.planet));
            let me = self
                .ships
                .get(&run.ship)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            self.quest_news(
                run.ship,
                "GalaxyNews.Quest.Successful.PlanetaryQuest",
                &[("Player", me), ("FromPlanet", from), ("ToPlanet", to)],
            );
        }
        if let Some(item) = e.as_ref().and_then(|e| e.item.clone()) {
            let it = self.tq_item(&item);
            if let Some(s) = self.ships.get_mut(&run.ship) {
                s.gear.equipment.push(it);
            }
        }
        let bonus = e.map_or(0, |e| e.quest.relation_bonus);
        self.tq_win_relation(run.planet, run.ship, bonus);
        self.tq_credit(run);
    }

    /// Зачёт победы в номерном квесте, в том числе из очереди скриптов.
    fn tq_credit(&mut self, run: &TqRun) {
        self.ach_add(run.ship, "QUEST", 1);
        self.script_log
            .push(format!("квест {}: победа, достижение QUEST", run.number));
    }

    /// Отношение планеты `planet` к игроку `ship` после победы в её квесте: прибавка
    /// заголовка `Δ`, при `Δ > 0` — `+ Round(обаяние · Δ · 0,2)`, зажим 0…100; затем видимое отношение < 20 — хранимое
    /// := 20. Планеты не коалиции и не пиратов — без изменений.
    fn tq_win_relation(&mut self, planet: PlanetId, ship: ShipId, mut bonus: i32) {
        let owner = self.planets.get(&planet).map(|p| p.owner);
        if bonus > 0
            && let Some(s) = self.ships.get(&ship)
        {
            let charm = crate::ai::buy::skill_of(self, s, 4);
            if charm > 0 {
                bonus += crate::speed::round_even(
                    f64::from(charm) * f64::from(bonus) * self.rules.balance.authority.charm,
                ) as i32;
            }
        }
        if matches!(owner, Some(0..=4) | Some(OWNER_PIRATES))
            && let Some(i) = self.ai.ranger_ids.iter().position(|r| *r == ship)
        {
            if let Some(r) = self
                .planets
                .get_mut(&planet)
                .and_then(|p| p.ai.relations.get_mut(i))
            {
                *r = (i32::from(*r) + bonus).clamp(0, 100) as u8;
            }
            let seen = self.planet_relation_to(planet, ship).unwrap_or(100);
            if seen < self.rules.balance.authority.friendly
                && let Some(r) = self
                    .planets
                    .get_mut(&planet)
                    .and_then(|p| p.ai.relations.get_mut(i))
            {
                *r = self.rules.balance.authority.friendly as u8;
            }
        }
    }

    /// Предмет-доказательство квеста: бесполезный предмет блока `name` со следующим номером предмета.
    fn tq_item(&mut self, name: &str) -> GearItem {
        let id = self.ai.next_item_id;
        self.ai.next_item_id = id.wrapping_add(1);
        self.parcel_item(name, id)
    }

    /// Сдача вида 2 у заказчика. Нет записи — сдавать нельзя.
    /// Есть запись — требуется названное доказательство либо можно сдать без него.
    pub(crate) fn tq_proof(&self, q: &Quest) -> Option<Option<&str>> {
        let entry = self.tq.get(&u32::from(q.number))?;
        if let Some(item) = entry.item.as_deref() {
            return Some(Some(item));
        }
        // В отличие от загрузки, здесь сравнение с None чувствительно к регистру.
        let key = format!("PlanetQuest.ItemForPlanetQuest.{}", q.number);
        let raw = self.ai.texts.get(&key)?;
        matches!(raw.trim(), "" | "None").then_some(None)
    }

    /// Сообщение правительства об успехе вида 2 (текст квеста).
    pub(crate) fn tq_success_text(&self, number: u16) -> String {
        self.tq
            .get(&u32::from(number))
            .map_or_else(String::new, |e| e.quest.success.clone())
    }

    /// Мир для сейва: во время тюремного квеста — мир до ареста, иначе этот.
    pub fn save_world(&mut self) -> &World {
        if self
            .tq_run
            .as_ref()
            .is_some_and(|r| r.prison && r.snapshot.is_some() && !r.others_played)
        {
            let prior = self.tq_run.as_mut().unwrap().snapshot.as_mut().unwrap();
            prior.scripts_on_save();
            prior.prepare_bridges();
            return prior;
        }
        self.scripts_on_save();
        self.prepare_bridges();
        self
    }

    /// Квест ушедшего из сети игрока — в сторону: слот нужен остальным (заявки боёв и квестов ждут его,
    /// `scripts/requests.rs`). `false` — квеста нет.
    pub fn tq_park(&mut self) -> bool {
        let Some(run) = self.tq_run.take() else {
            return false;
        };
        self.script_log
            .push(format!("квест {}: ждёт игрока {}", run.name, run.owner));
        self.tq_parked.push(run);
        true
    }

    /// Слот свободен — отложенный квест первого из `online`, кто может его продолжить. `true` — квест снова идёт.
    pub fn tq_unpark(&mut self, online: &[PlayerId]) -> bool {
        if self.tq_run.is_some() {
            return false;
        }
        while let Some(i) = self.tq_parked.iter().position(|r| {
            online.contains(&r.owner)
                && !self.in_prison_quest(r.owner)
                && self.players.get(&r.owner).is_some_and(|p| p.dead.is_none())
        }) {
            let r = self.tq_parked.remove(i);
            // Задание планеты могло исчезнуть или игрок сменил место (например, в старом сохранении).
            if r.from != 0
                && r.script.is_none()
                && !r.prison
                && !self.ships.get(&r.ship).is_some_and(|s| {
                    s.player == Some(r.owner)
                        && s.planet == Some(r.planet)
                        && !s.hyper
                        && s.ai.quests.iter().any(|q| {
                            q.kind == PLANET_QUEST
                                && !q.done
                                && q.target == r.planet
                                && q.planet == r.from
                                && self.tq_number(q) == Some(r.number)
                        })
                })
            {
                if let Some(s) = self.ships.get_mut(&r.ship) {
                    r.money_limit(&mut s.ai.money);
                }
                self.upsert_message(r.ship, "", 0, self.day as i32,
                    format!("Квест «{}» прерван. Для продолжения нужны задание и посадка на его планете.", r.name));
                continue;
            }
            self.tq_run = Some(r);
            return true;
        }
        false
    }

    /// При загрузке исходный файл берём из той же записи установки. Не вызываем старт:
    /// выборы, экран, параметры, обе последовательности случайных чисел уже записаны. Квест, которого в установке больше
    /// нет или который изменился вместе с модом, загрузке партии не мешает: он закрыт без исхода.
    pub fn restore_quest(
        &mut self,
        mut restore_snapshot: impl FnMut(&mut World),
    ) -> Result<(), String> {
        if let Err(e) = self.restore_run(&mut restore_snapshot)
            && let Some(run) = self.tq_run.take()
        {
            self.drop_lost_run(*run, &e);
        }
        // Отложенный квест — один у игрока, и мир до него не нужен: гибель в квесте — провал задания, а не возврат мира.
        // Каждый такой мир из присланного файла заново загружал бы данные игры.
        let mut seen = std::collections::BTreeSet::new();
        self.tq_parked.retain(|r| seen.insert(r.owner));
        for r in &mut self.tq_parked {
            r.snapshot = None;
        }
        for parked in std::mem::take(&mut self.tq_parked) {
            let run = self.tq_run.replace(parked);
            let r = self.restore_run(&mut restore_snapshot);
            match (std::mem::replace(&mut self.tq_run, run), r) {
                (Some(p), Ok(())) => self.tq_parked.push(p),
                (Some(p), Err(e)) => self.drop_lost_run(*p, &e),
                (None, _) => {}
            }
        }
        Ok(())
    }

    /// Незаконченный квест, который нельзя продолжить, закрыт без исхода: деньги — не выше предела, номер квеста остаётся
    /// на планете. Задание правительства снято без провала, если квеста в установке нет совсем, иначе его можно начать
    /// заново. Заявка скрипта получает итог 3, как у квеста, которого нет. Тюремный начинается заново с оставшимся сроком.
    pub(crate) fn drop_lost_run(&mut self, run: TqRun, why: &str) {
        self.script_log.push(format!(
            "квест {} игрока {}: снят — {why}",
            run.name, run.owner
        ));
        if let Some(s) = self.ships.get_mut(&run.ship) {
            run.money_limit(&mut s.ai.money);
        }
        let gone = !self.tq.contains_key(&run.number);
        let what = if run.prison {
            let days = run.param(crate::prison_run::PRISON_SENTENCE).unwrap_or(1);
            self.prison_quest_forced(run.owner, run.ship, run.planet, Some(days));
            if self.in_prison_quest(run.owner) {
                "начат заново с оставшимся сроком"
            } else {
                "прерван, вы на свободе"
            }
        } else if run.script.is_some() {
            "прерван и засчитан как провал"
        } else if gone {
            "прерван, задание снято без потерь"
        } else {
            "прерван, его можно начать заново"
        };
        let text =
            format!("Текстовый квест изменился или пропал из игры вместе с модом. Он {what}.");
        self.upsert_message(run.ship, "", 0, self.day as i32, text);
        if run.prison {
            return;
        }
        if let Some(q) = &run.script {
            let old = self.script_speaker.replace(run.ship);
            self.settle_request(q.script, &q.file, "GQuestStatus", 3);
            self.script_speaker = old;
        } else if gone && let Some(s) = self.ships.get_mut(&run.ship) {
            let ai = &mut s.ai;
            ai.quests.retain(|q| {
                if q.kind != PLANET_QUEST || q.target != run.planet || q.done {
                    return true;
                }
                let key = format!("ZP_{}_{}", q.planet, q.number);
                ai.messages.retain(|m| m.kind != 3 || m.key != key);
                false
            });
        }
    }

    /// То же для квеста в общем слоте.
    pub(crate) fn restore_run(
        &mut self,
        restore_snapshot: &mut dyn FnMut(&mut World),
    ) -> Result<(), String> {
        let Some(r) = self.tq_run.as_deref_mut() else {
            return Ok(());
        };
        let entry = self
            .tq
            .get(&r.number)
            .filter(|e| e.name == r.name)
            .or_else(|| self.tq_named.values().find(|e| e.name == r.name))
            .ok_or_else(|| format!("в установке отсутствует квест {}", r.name))?;
        if !r.game.reattach(Arc::clone(&entry.quest)) {
            return Err(format!(
                "структура квеста {} не совпадает с сохранением",
                r.name
            ));
        }
        // Мир до квеста, посреди другого квеста, не возвращают: гибель в квесте и без него — провал задания.
        r.snapshot.take_if(|before| before.tq_run.is_some());
        if let Some(before) = r.snapshot.as_deref_mut() {
            restore_snapshot(before);
            // Мир до квеста — такая же загруженная партия: поправки чтения и погибшие станции.
            before.after_load();
        }
        Ok(())
    }

    /// Экран квеста для клиента; `None` — квест не идёт.
    pub fn tq_view(&self) -> Option<&TqRun> {
        self.tq_run.as_deref()
    }
}
