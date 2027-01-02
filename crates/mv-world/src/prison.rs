//! Тюрьма игрока.
//!
//! - Дорога в тюрьму — ответ «в тюрьму» на экране правительства: при «войне» (видимое отношение планеты < 10, нет
//!   заявок скриптов, планета не главная пиратская) вход в правительство даёт приветствие «тюрьма» — текст по владельцу
//!   игрока, единственный ответ по владельцу планеты; после сдачи в планетарном бою с выбором тюрьмы — тот же ответ.
//! - Арест: мир до ареста — снимок квеста (гибель и сейв в тюрьме возвращают его); флаг,
//!   победы «обычные» и «пираты» := 0, отношения, прощение военных и пиратов клана звезды; тюремный квест `Prison` /
//!   `PirateClanPrison` по владельцу планеты.
//! - Выход: победа (`World::prison_win`) — флаг 0, отсидки `+1`, прощение военных галактики, экран «после
//!   тюрьмы» и «Далее» (`World::prison_continue`); побег (`World::prison_escape`) — флаг 0, «война», взлёт или ангар;
//!   гибель — мир до ареста (снимок квеста).

use crate::cmd::Reject;
use crate::gov::{GovTalk, Line, Talk};
use crate::model::*;

/// Исход побега для клиента: взлёт лёг (карта звезды).
pub const EXIT_TAKEOFF: &str = "takeoff";
/// Исход побега для клиента: взлёт не лёг — экран ангара без сообщения.
pub const EXIT_HANGAR: &str = "hangar";

/// Приветствие «тюрьма» или «после тюрьмы»: реплика, ключ единственного ответа и
/// после ли это победы (ответ — «Далее», иначе — «в тюрьму»).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PrisonTalk {
    pub line: Line,
    pub answer: Line,
    pub freed: bool,
}

/// Зерно варианта реплик тюрьмы.
const C_PRISON_GOV: i32 = 81_263;

/// Блок ключей тюрьмы по владельцу: пираты (7) — `FormGov.PirateClanPrison`, иначе `FormGov.Prison`.
fn block(pirate: bool) -> &'static str {
    if pirate {
        "FormGov.PirateClanPrison"
    } else {
        "FormGov.Prison"
    }
}

/// Имя тюремного квеста (`PlanetQuest.PlanetQuest`) по владельцу **планеты**.
fn quest_name(pirate_planet: bool) -> &'static str {
    if pirate_planet {
        "PirateClanPrison"
    } else {
        "Prison"
    }
}

impl World {
    /// При поздней «войне» игрок уже мог быть в ангаре. Учитываем отношение при посадке,
    /// в том числе для корабля, вошедшего в партию на планете.
    pub(crate) fn note_prison_landing(&mut self, sid: ShipId) {
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let Some(player) = s.player else { return };
        let war = s
            .planet
            .filter(|_| !s.ai.in_prison && self.prison_locked(sid));
        if let Some(p) = self.players.get_mut(&player) {
            p.war_landing = war;
            p.surrender_on = None;
            p.prison_offer = None;
        }
    }

    /// «Война» для тюрьмы: корабль игрока, видимое отношение планеты к нему < 10, заявок скриптов у этого игрока
    /// нет, планета не главная пиратская.
    pub(crate) fn prison_due(&self, sid: ShipId, planet: PlanetId) -> bool {
        let (Some(s), Some(p)) = (self.ships.get(&sid), self.planets.get(&planet)) else {
            return false;
        };
        let v = crate::ai::view::View::new(self);
        self.is_player_ship(s)
            && !self
                .script_requests
                .iter()
                .any(|r| r.owner().or_else(|| crate::scripts::script_player(self)) == Some(sid))
            && p.owner != crate::ai::view::OWNER_DOMINATORS
            && !p.ai.main_pirate
            && crate::ai::ranger::planet_relation(&v, p, s) < self.rules.balance.authority.arrest
    }

    /// Замок «конца хода»: корабль игрока сел на планету (не на станцию) и видимое отношение её к
    /// нему — «война» (< 10); взлёт, уже отданный побегом, не заперт. Взлёт из ангара замок не держит.
    /// У главной пиратской «войны» для стоящего на ней игрока не бывает — замка нет.
    pub fn prison_locked(&self, sid: ShipId) -> bool {
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        let Some(p) = s
            .landed_on()
            .filter(|_| s.docked.is_none() && s.order.kind != OrderKind::TakeOff)
            .and_then(|p| self.planets.get(&p))
        else {
            return false;
        };
        let v = crate::ai::view::View::new(self);
        p.owner != crate::ai::view::OWNER_DOMINATORS
            && !p.ai.main_pirate
            && self.is_player_ship(s)
            && crate::ai::ranger::planet_relation(&v, p, s) < self.rules.balance.authority.arrest
    }

    /// Ответ «в тюрьму» — по владельцу **планеты**; вариант у этих ключей один.
    pub(crate) fn prison_answer(&self, planet: PlanetId) -> Line {
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        self.prison_line(planet, &format!("{}.PlayerGoToPrison", block(pirate)))
    }

    /// Реплика правительства планеты `planet` с ключом `key` (вариант — от зерна планеты и дня).
    pub(crate) fn prison_line(&self, planet: PlanetId, key: &str) -> Line {
        let seed = self.planets.get(&planet).map_or(0, |p| p.seed);
        let z = (self.day as i32 / 10)
            .wrapping_mul(seed)
            .wrapping_add(C_PRISON_GOV);
        Line {
            key: key.to_string(),
            pick: z as u32,
        }
    }

    /// Приветствие «тюрьма»: текст `GovBeforePrison` по владельцу **игрока** (пират — `PirateClanPrison`),
    /// единственный ответ по владельцу планеты.
    pub(crate) fn prison_greeting(&self, sid: ShipId, planet: PlanetId) -> PrisonTalk {
        let pirate = self
            .ships
            .get(&sid)
            .is_some_and(|s| s.owner == crate::ai::view::OWNER_PIRATES);
        PrisonTalk {
            line: self.prison_line(planet, &format!("{}.GovBeforePrison", block(pirate))),
            answer: self.prison_answer(planet),
            freed: false,
        }
    }
}

/// Цель приказа — корабль `sid`: следование или стыковка.
fn aims_at(o: &Order, sid: ShipId) -> bool {
    match o.kind {
        OrderKind::Follow => o.obj == sid,
        OrderKind::Land => o.obj == (sid | OBJ_SHIP_BIT),
        _ => false,
    }
}

pub(crate) struct Arrest {
    who: ShipId,
    star: StarId,
    planet: PlanetId,
    pirate: bool,
}

impl Arrest {
    pub(crate) fn of(me: &Ship, planet: PlanetId) -> Arrest {
        Arrest {
            who: me.id,
            star: me.star,
            planet,
            pirate: me.look.label == crate::ai::view::LABEL_PIRATE,
        }
    }

    pub(crate) fn forgives(&self, x: &Ship) -> bool {
        let military = x.look.label == crate::ai::view::LABEL_MILITARY;
        x.ai.enemy == self.who
            && x.id != self.who
            && if self.pirate {
                x.star == self.star || (military && x.ai.home == self.planet)
            } else {
                military && x.star == self.star
            }
    }

    /// Враг := нет; `true` — приказ `order` корабля надо снять (рейнджер — его цель; абсолютный приказ скрипта остаётся).
    pub(crate) fn forgive(&self, x: &mut Ship, order: &Order) -> bool {
        x.ai.enemy = 0;
        !self.pirate && x.ai.script_absolute == 0 && aims_at(order, self.who)
    }
}

impl World {
    /// Задержание NPC `sid` на планете `planet` со сроком `days` — всё, кроме его собственной
    /// записи: прощение ([`Arrest`]), затем отношения и новость рейнджера или пузырь пирата. `orders` — приказы, уже
    /// выданные этой звездой в эти сутки: снятый приказ уходит и оттуда.
    pub(crate) fn npc_arrested(
        &mut self,
        sid: ShipId,
        planet: PlanetId,
        days: u32,
        orders: &mut Vec<(ShipId, Order)>,
    ) {
        let Some(a) = self.ships.get(&sid).map(|s| Arrest::of(s, planet)) else {
            return;
        };
        for x in self.ships.values_mut().filter(|x| a.forgives(x)) {
            let given = orders.iter().rev().find(|(id, _)| *id == x.id);
            let order = given.map_or(x.order, |g| g.1);
            if a.forgive(x, &order) {
                // «Состояние» приказа остаётся ([`Order::clear`]; `regress_menu_A` 310, задержан рейнджер 91).
                x.order = order;
                x.order.clear();
                x.ai.absolute = false;
                orders.retain(|(id, _)| *id != x.id);
            }
        }
        if a.pirate {
            for x in self
                .garrison
                .get_mut(&planet)
                .into_iter()
                .flatten()
                .filter(|x| x.ai.enemy == sid)
            {
                x.ai.enemy = 0;
            }
            self.pirate_arrested(sid, planet, days);
        } else {
            self.ranger_arrested(sid, planet, days);
        }
    }

    /// Задержание рейнджера-NPC на планете `planet` со сроком `days`: на
    /// пиратской — главной пиратской (нет её — этой) `+80`, и всё; на планете расы — этой `+80` (с обаянием), у планет
    /// коалиции — не ниже 45. Срок 0 (рейнджерша) — ни новости, ни пузыря; иначе новость вида 40. Положение «нейтральный»
    /// даёт пересчёт положений звезды по сроку. `regress_menu_A` 306, 310: рейнджеры 199 и 91 — отношения 26 → 100 и
    /// 0 → 96 (обаяние 1), новости «На целых 3 / 2 мес.».
    pub(crate) fn ranger_arrested(&mut self, sid: ShipId, planet: PlanetId, days: u32) {
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let (name, seed, star) = (s.name.clone(), s.seed, s.star);
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        let target = if pirate {
            self.main_pirate_planet().unwrap_or(planet)
        } else {
            planet
        };
        self.player_relation_add(target, sid, self.rules.balance.authority.forgive);
        let floor = self.rules.balance.authority.ranger_floor;
        if !pirate && let Some(i) = self.ai.ranger_ids.iter().position(|r| *r == sid) {
            for p in self
                .planets
                .values_mut()
                .filter(|p| (0..=4).contains(&p.owner))
            {
                if let Some(r) = p.ai.relations.get_mut(i)
                    && *r < floor
                {
                    *r = floor;
                }
            }
        }
        if days == 0 {
            return;
        }
        let text = self.arrest_news((sid, name, seed, star), planet, days, "Ranger");
        self.ai.add_news(40, self.day, text);
    }

    /// Задержание пирата-NPC: новости галактики нет, только пузырь игрокам его звезды.
    pub(crate) fn pirate_arrested(&mut self, sid: ShipId, planet: PlanetId, days: u32) {
        if let Some(s) = self.ships.get(&sid) {
            let who = (sid, s.name.clone(), s.seed, s.star);
            self.arrest_news(who, planet, days, "Pirate");
        }
    }

    /// Текст `GalaxyNews.GoToPrison.<kind>` о корабле (номер, имя, зерно, звезда) и пузырь игрокам в той же звезде в
    /// обычном космосе, пока коалиция не разбита.
    fn arrest_news(
        &mut self,
        (sid, name, seed, star): (ShipId, String, u32, StarId),
        planet: PlanetId,
        days: u32,
        kind: &str,
    ) -> String {
        let planet_name = (self.planets.get(&planet))
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let subs = [
            ("Star", self.star_name(star)),
            ("Planet", planet_name),
            ("Month", (days / 30).to_string()),
            ("Name", name),
            ("FullName", self.full_ship_name(sid)),
        ];
        let off = (seed as i32).wrapping_add((self.day / 10) as i32);
        let text = self.news_text(&format!("GalaxyNews.GoToPrison.{kind}"), off, &subs);
        if !self.coalition_beaten() && self.day > self.rules.balance.bulletin.first {
            let near: Vec<ShipId> = (self.ships.in_star(star))
                .filter(|s| self.is_player_ship(s) && crate::ship_talk::in_open_space(s))
                .map(|s| s.id)
                .collect();
            // Вид 40 — новость с сообщением. Достаточно одного игрока-свидетеля,
            // тогда сообщение получает вся партия. Задержание пирата остаётся местным.
            if kind == "Ranger" {
                if !near.is_empty() {
                    self.news_message(&text);
                }
            } else {
                for id in near {
                    self.upsert_message(id, "", 0, self.day as i32, text.clone());
                }
            }
        }
        text
    }

    /// Ответ «в тюрьму»: только на приветствии «тюрьма» и пока квеста нет. Автосейв — до шагов ареста; затем шаги ареста и тюремный квест (экран рассылает сервер).
    pub(crate) fn go_to_prison(
        &mut self,
        player: PlayerId,
        sid: ShipId,
    ) -> Result<GovTalk, Reject> {
        let planet = self.gov_planet(sid)?;
        let offered = self
            .players
            .get(&player)
            .and_then(|p| p.prison_offer.as_ref())
            .is_some_and(|p| !p.freed);
        if !offered || self.in_prison_quest(player) {
            return Err(Reject::NoTalk);
        }
        self.autosave_before(player, false);
        // Отношения после ареста снимают замок «войны». При отсутствии квеста победы не теряются.
        let wins = self.ships[&sid].ai.system_wins;
        self.prison_arrest(sid, planet);
        let talk = self.prison_quest(player, sid, planet);
        if !self.in_prison_quest(player)
            && let Some(s) = self.ships.get_mut(&sid)
        {
            s.ai.system_wins = wins;
        }
        Ok(talk)
    }

    /// Тюремный квест по владельцу планеты. Если запуск невозможен, игрок видит экран освобождения.
    pub(crate) fn prison_quest(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        planet: PlanetId,
    ) -> GovTalk {
        self.prison_quest_forced(player, sid, planet, None);
        if !self.in_prison_quest(player)
            && let Some(talk) = self.players.get(&player).and_then(|p| p.talk.clone())
        {
            return talk;
        }
        GovTalk {
            planet,
            handed: None,
            greeting: None,
            ceremony: None,
            talk: None,
            prison: None,
        }
    }

    /// [`World::prison_quest`] с оставшимся сроком `days`.
    pub(crate) fn prison_quest_forced(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        planet: PlanetId,
        days: Option<i32>,
    ) {
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        let name = quest_name(pirate);
        let force: Vec<(usize, i32)> = days
            .map(|d| (crate::prison_run::PRISON_SENTENCE, d))
            .into_iter()
            .collect();
        // Общий квест партии на время старта — в сторону: у севшего свой.
        let general = self.tq_run.take();
        if self.tq_start_inner(player, sid, name, None, None, true, &force) {
            self.park_prison_run();
        } else {
            self.script_log.push(format!(
                "тюрьма: квест «{name}» отсутствует или не запускается, игрок {player} освобождён без зачёта"
            ));
            self.prison_release(player, sid, planet, false);
        }
        self.tq_run = general;
    }

    /// Шаги ареста: флаг «в тюрьме»; победы в системе «обычные» и «пираты» := 0; отношения — у пиратской
    /// планеты главная пиратская (нет — эта) `+80`, иначе эта `+80`, массовое «не ниже 20» по коалиции галактики (запись
    /// прямо, событие `[1, 20, 31]`) и `+30` коалиции созвездия игрока правилом; военные и пираты клана звезды игрока,
    /// у кого враг — игрок: враг := нет, приказ на игрока — снят, кроме корабля с абсолютным приказом скрипта.
    pub(crate) fn prison_arrest(&mut self, sid: ShipId, planet: PlanetId) {
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        s.ai.in_prison = true;
        if let Some(p) = s.player.and_then(|p| self.players.get_mut(&p)) {
            p.war_landing = None;
        }
        s.ai.system_wins[1] = 0;
        s.ai.system_wins[2] = 0;
        let star = s.star;
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        let coalition = |o: i32| (0..=4).contains(&o);
        if pirate {
            let target = self.main_pirate_planet().unwrap_or(planet);
            self.player_relation_add(target, sid, self.rules.balance.authority.forgive);
        } else {
            self.player_relation_add(planet, sid, self.rules.balance.authority.forgive);
            if let Some(i) = self.ai.ranger_ids.iter().position(|r| *r == sid) {
                for p in self.planets.values_mut().filter(|p| coalition(p.owner)) {
                    if let Some(r) = p.ai.relations.get_mut(i)
                        && *r < self.rules.balance.authority.floor
                    {
                        *r = self.rules.balance.authority.floor;
                    }
                }
            }
            self.reputation_event(1, i32::from(self.rules.balance.authority.floor), 31);
            let cons = self.stars.get(&star).map(|x| x.ai.constellation);
            let near: Vec<PlanetId> = self
                .planets
                .values()
                .filter(|p| {
                    coalition(p.owner)
                        && self.stars.get(&p.star).map(|x| x.ai.constellation) == cons
                })
                .map(|p| p.id)
                .collect();
            for p in near {
                self.player_relation_add(p, sid, self.rules.balance.authority.others);
            }
        }
        for x in self.ships.values_mut().filter(|x| x.star == star) {
            let guard = x.look.label == crate::ai::view::LABEL_MILITARY
                || (x.look.label == crate::ai::view::LABEL_PIRATE && x.look.pirate_kind != 0);
            if guard && x.ai.enemy == sid {
                x.ai.enemy = 0;
                // Приказ под замком скрипта остаётся, как и при задержании NPC ([`Arrest::forgive`]).
                if x.ai.script_absolute == 0 && aims_at(&x.order, sid) {
                    x.order.clear();
                    x.ai.absolute = false;
                }
            }
        }
        self.script_log
            .push(format!("тюрьма: арест корабля {sid} на планете {planet}"));
    }

    pub(crate) fn prison_win(&mut self, player: PlayerId, sid: ShipId, planet: PlanetId) {
        self.prison_release(player, sid, planet, true);
    }

    /// Выход из тюрьмы как после срока; `served` — срок отсижен (счёт отсидок и `PRISON`), иначе залог другого
    /// игрока: выход тот же, без счёта.
    pub(crate) fn prison_release(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        planet: PlanetId,
        served: bool,
    ) {
        self.quest_screen_left(player, sid);
        let jailed = self.ships.get(&sid).and_then(|s| self.standing_of(s));
        if let Some(s) = self.ships.get_mut(&sid) {
            if let Some(v) = jailed {
                s.ai.standing = v;
            }
            s.ai.in_prison = false;
            if served {
                s.ai.prison_stays = s.ai.prison_stays.saturating_add(1);
            }
        }
        if served {
            self.ach_add(sid, "PRISON", 1);
        }
        let mut military = Vec::new();
        for x in self
            .ships
            .values_mut()
            .chain(self.garrison.values_mut().flat_map(|g| g.iter_mut()))
            .filter(|x| x.look.label == crate::ai::view::LABEL_MILITARY)
            // Обход — по спискам военных планет: выпавшие из них не прощают.
            .filter(|x| self.disowned.get(&x.id) != Some(&x.ai.home))
        {
            if x.ai.enemy == sid {
                x.ai.enemy = 0;
            }
            military.push(x.id);
        }
        if let Some(s) = self.ships.get_mut(&sid)
            && s.ai.enemy != 0
            && military.contains(&s.ai.enemy)
        {
            s.ai.enemy = 0;
        }
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        let t = PrisonTalk {
            line: self.prison_line(planet, &format!("{}.GovAfterPrison", block(pirate))),
            answer: self.prison_line(planet, "FormGov.I_Continue"),
            freed: true,
        };
        if let Some(pl) = self.players.get_mut(&player) {
            pl.war_landing = None;
            pl.prison_offer = Some(t.clone());
            pl.talk = Some(GovTalk {
                planet,
                handed: None,
                greeting: None,
                ceremony: None,
                talk: None,
                prison: Some(t),
            });
        }
    }

    /// «Далее» после тюрьмы: `GovAfterPrisonNext` (по владельцу планеты) и главное меню; готовое задание
    /// сдаётся сразу после, при сборке меню ([`World::gov_command`]), его текст заменяет `GovAfterPrisonNext`; церемонии нет (ждёт следующего входа).
    pub(crate) fn prison_continue(
        &mut self,
        player: PlayerId,
        sid: ShipId,
    ) -> Result<GovTalk, Reject> {
        let planet = self.gov_planet(sid)?;
        let freed = self
            .players
            .get(&player)
            .and_then(|p| p.prison_offer.as_ref())
            .is_some_and(|p| p.freed);
        if !freed {
            return Err(Reject::NoTalk);
        }
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        let text = self.prison_line(planet, &format!("{}.GovAfterPrisonNext", block(pirate)));
        Ok(GovTalk {
            planet,
            handed: None,
            greeting: None,
            ceremony: None,
            talk: Some(Talk::Refuse(text)),
            prison: None,
        })
    }

    /// Побег: флаг 0; отношение этой планеты (у пиратской при живой главной пиратской — главной) := «война» (5)
    /// прямо; чистка сообщений и приказ «взлёт» без автосейва и проверок систем и топлива. Не ложится при абсолютном
    /// приказе скрипта или скорости ≤ 0 — экран ангара. Исход — клиенту в [`Player::prison_exit`].
    pub(crate) fn prison_escape(&mut self, player: PlayerId, sid: ShipId, planet: PlanetId) {
        self.quest_screen_left(player, sid);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.in_prison = false;
        }
        let pirate = self
            .planets
            .get(&planet)
            .is_some_and(|p| p.owner == crate::ai::view::OWNER_PIRATES);
        let target = if pirate {
            self.main_pirate_planet().unwrap_or(planet)
        } else {
            planet
        };
        let escape = self.rules.balance.authority.escape;
        if let Some(r) = self.raw_relation(target, sid) {
            *r = escape;
        }
        self.clean_messages(sid);
        let can = self
            .ships
            .get(&sid)
            .is_some_and(|s| !s.ai.absolute && self.day_speed(s) > 0.0);
        let takeoff = can
            && self.give_order(
                sid,
                Order {
                    kind: OrderKind::TakeOff,
                    ..Order::none()
                },
            );
        if takeoff {
            self.flight_stop(player);
        }
        let exit = if takeoff { EXIT_TAKEOFF } else { EXIT_HANGAR };
        let day = self.day;
        if let Some(pl) = self.players.get_mut(&player) {
            pl.war_landing = None;
            pl.prison_exit = Some(exit);
            pl.escape_day = takeoff.then_some(day);
        }
        self.script_log
            .push(format!("тюрьма: побег корабля {sid}, исход {exit}"));
    }
}
