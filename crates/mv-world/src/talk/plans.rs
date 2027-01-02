//! Военные планы базы `CB`: обзор войны по долям звёзд, меню планов, ответы «о
//! званиях» и «о захвате», набег (`WarOperation`) и перенос базы (`Relocate`).
//!
//! Набег: цена `Н(Огромные(2))` (надбавка ×1,5 за каждое событие «игрок заказал набег / засаду» не старше 60 суток, до
//! сотен); цель — звезда с наибольшим числом «доступных» клановых пиратов в досягаемости; отправка проходами по звёздам
//! от цели, тяга `I[1, 10]` генератора базы, `< 3` — прыжок к цели «абсолютно». Перенос: список звёзд раз в 60 суток, цена `Ц(Z)`; согласие — телепорт базы к `Z`, доминион переходит сразу.
//!
//! Штурм (`Assault`, коалиции и доминаторов): список как у переноса с порогом `U ≥ 0,8`, цена `Н(Ц(Z) · 2,5)`,
//! согласие — звезда перелёта базы := цель, день := N + 12.
//!
//! Засада (`Ambush`): цель — ближайшая операция коалиции (группа военной операции или военная база в пути), отказы
//! «нет операций», «нескоро» (> 21 суток), «уже летят», «мало пиратов» (< 8 свободных клановых), цена `Н(Ц(Z) · 1,5)`;
//! согласие — событие `PlayerOrdersPirateAmbush`, звезда перелёта := цель, день := N + 12 (пиратская) или N + 16.
//!
//! Звук `Sound.Sell` согласия — с ответом (протокол 115).
//!
//! Дни разгрома Террона, Келлера и Блазера — поля 8…10.

use super::menu::Sec;
use super::{StationTalk, TalkLine, yellow};
use crate::ai::rng::ShipRng;
use crate::ai::view::OWNER_PIRATES;
use crate::ai::view::{LABEL_PIRATE, SIDE_COALITION, SIDE_DOMINATORS, SIDE_PIRATES};
use crate::model::*;
use crate::money::Size;

/// Шаг военных планов.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Plans {
    Overview,
    Menu,
    Ranks,
    Capture,
    Raid,
    RaidYes,
    RaidNo,
    Relocate,
    RelocateTo(StarId),
    RelocateRefuse,
    /// Засада: цель — ближайшая операция коалиции.
    Ambush,
    AmbushYes,
    AmbushRefuse,
    /// Штурм: `true` — доминаторской звезды (`PlayerSend2`), иначе коалиционной.
    Assault(bool),
    AssaultTo(bool, StarId),
    AssaultRefuse(bool),
    /// Согласие на показанное: цена набега; звезда и цена засады; звезда и цена штурма. `…Yes` и `AssaultTo` — из разговоров прежних сохранений.
    RaidFor(i64),
    AmbushFor(StarId, i64),
    AssaultFor(bool, StarId, i64),
}

fn key(n: &str) -> String {
    format!("FormRuins.CB.WarPlans.{n}")
}

/// Ключ обзора по доле пиратских звёзд `П%`.
fn share_key(p: i64) -> &'static str {
    match p {
        ..=9 => "CBAnswerWeControlMore00Percent",
        10..=22 => "CBAnswerWeControlMore10Percent",
        23..=35 => "CBAnswerWeControlMore30Percent",
        36..=59 => "CBAnswerWeControlMore50Percent",
        60..=89 => "CBAnswerWeControlMore70Percent",
        90..=99 => "CBAnswerWeControlMore90Percent",
        _ => "CBAnswerWeControl100Percent",
    }
}

/// Разовое Si берёт остаток от самого зерна без шага генератора.
fn plans_si(seed: u32, lo: i32, hi: i32) -> i32 {
    let span = (i64::from(hi) - i64::from(lo) + 1).max(1);
    (i64::from(lo) + i64::from(seed) % span) as i32
}

impl World {
    fn plans_turn(&self, i: usize) -> i64 {
        self.ai.boss_turns.get(i).copied().unwrap_or(0)
    }

    /// Строка «военные планы» в меню базы: нет при пиратской победе вида 3; серая, если база не в обычном космосе или не
    /// доминион своей звезды.
    pub(super) fn plans_line(&self, st: ShipId) -> Option<bool> {
        if self.plans_turn(12) == 3 {
            return None;
        }
        let base = self.ships.get(&st)?;
        let home = self
            .stars
            .get(&base.star)
            .is_some_and(|x| x.ai.dominion == st);
        Some(!base.hyper && home)
    }

    /// Надбавка за частые заказы `Н(цена)`: события галактики от новых к старым, пока не старше 60 суток; за
    /// каждый заказ набега или засады — ×1,5 (до 10⁸); итог округлён и усечён до сотен.
    pub fn war_surcharge(&self, price: f64) -> i64 {
        let n = self.day as i32;
        let mut p = price;
        for e in self.ai.events.iter().rev() {
            if e.day + self.rules.balance.operations.recent < n {
                break;
            }
            if matches!(
                e.kind.as_str(),
                "PlayerOrdersPirateRaid" | "PlayerOrdersPirateAmbush"
            ) {
                p = (p * self.rules.balance.operations.markup)
                    .min(self.rules.balance.operations.cap);
            }
        }
        (p.round_ties_even() as i64).div_euclid(100) * 100
    }

    /// Цена переноса к звезде `z`: `min(10⁸, Round((р² + 6400) · Si[Огр div 2, 2·Огр](зерно Z + 1171 +
    /// зерно звезды базы) / 6400 · (100 − d) / 100))`.
    pub fn relocate_cost(&self, sid: ShipId, st: ShipId, z: StarId) -> i64 {
        let (Some(s), Some(base)) = (self.ships.get(&sid), self.ships.get(&st)) else {
            return 0;
        };
        let (Some(a), Some(b)) = (self.stars.get(&base.star), self.stars.get(&z)) else {
            return 0;
        };
        let huge = self.galaxy_money(Size::Huge, 2) as i32;
        let seed = (b.seed as u32)
            .wrapping_add(1171)
            .wrapping_add(a.seed as u32);
        let k = plans_si(
            seed,
            huge / self.rules.balance.operations.min_div,
            self.rules.balance.operations.max_mul * huge,
        );
        let r2 = (a.x - b.x).powi(2) + (a.y - b.y).powi(2);
        let d = self.pirate_discount(s);
        let p = ((r2 + self.rules.balance.operations.scale) * f64::from(k)
            / self.rules.balance.operations.scale
            * (100 - d) as f64
            / 100.0)
            .round_ties_even();
        p.min(self.rules.balance.operations.cap) as i64
    }

    /// Звёзды переноса базы `st` для игрока `sid`, по порядку обхода: (звезда, цена).
    pub fn relocate_offer(&self, sid: ShipId, st: ShipId) -> Vec<(StarId, i64)> {
        let (Some(s), Some(base)) = (self.ships.get(&sid), self.ships.get(&st)) else {
            return Vec::new();
        };
        if s.ai.no_jump {
            return Vec::new();
        }
        let v = crate::ai::view::View::new(self);
        let order = v.stars_by_dist(s.star);
        let n = order.len() as i32;
        if n < 2 {
            return Vec::new();
        }
        let period = self.day / self.rules.balance.operations.period;
        let mut idx = plans_si(
            base.seed
                .wrapping_add(self.ai.seed as u32)
                .wrapping_add(period)
                .wrapping_add(1141),
            1,
            n - 1,
        );
        let sector = |z: StarId| self.stars.get(&z).map_or(0, |x| x.ai.constellation);
        let visible = |c: u32| self.sector_open_for(Some(sid), c);
        let base_sector = sector(base.star);
        let stations_in = |pred: &dyn Fn(&Ship) -> bool| {
            self.ships
                .values()
                .filter(|x| (6..=12).contains(&x.ship_type) && pred(x))
                .count()
        };
        let mut used: Vec<u32> = Vec::new();
        let mut out = Vec::new();
        for _ in 0..n - 1 {
            idx = if idx >= n - 1 { 1 } else { idx + 1 };
            let z = order[idx as usize];
            let Some(star) = self.stars.get(&z) else {
                continue;
            };
            let c = star.ai.constellation;
            if star.ai.no_dominators || used.contains(&c) {
                continue;
            }
            let u = ShipRng(
                base.seed
                    .wrapping_add(star.seed as u32)
                    .wrapping_add(period)
                    .wrapping_add(1387),
            )
            .unit();
            if u < self.rules.balance.operations.skip_move || c == 20 {
                continue;
            }
            let cb_in_sector = self
                .ships
                .values()
                .any(|x| x.id != st && sector(x.star) == c && self.station_kind(x.id) == "CB");
            if cb_in_sector && c != base_sector {
                continue;
            }
            let stars_in_sector = self
                .stars
                .values()
                .filter(|x| x.ai.constellation == c)
                .count();
            if stations_in(&|x: &Ship| sector(x.star) == c) >= stars_in_sector {
                continue;
            }
            let dominators = self.ships.values().any(|x| {
                x.star == z && !x.hyper && x.look.label == crate::ai::view::LABEL_DOMINATOR
            });
            if star.ai.dominion != 0
                || stations_in(&|x: &Ship| x.star == z) > self.rules.balance.operations.stations
                || dominators
                || star.ai.control[0] != SIDE_PIRATES
                || star.ai.battle
                || star.ai.faction
                || z == base.star
                || !visible(c)
            {
                continue;
            }
            used.push(c);
            out.push((z, self.relocate_cost(sid, st, z)));
        }
        out
    }

    /// Звёзды штурма: список как у переноса — начало и шаги, `U ≥ 0,8`; звезда годна, если доминаторы
    /// в неё приходят, созвездия ещё нет в списке, не 20-е, в созвездии нет базы `CB`, звезда не доминион, сторона —
    /// коалиция (`dom` — доминаторы), без своей фракции, не звезда базы, созвездие видно. Цена — `Н(Ц(Z) · 2,5)`.
    pub fn assault_offer(&self, sid: ShipId, st: ShipId, dom: bool) -> Vec<(StarId, i64)> {
        let (Some(s), Some(base)) = (self.ships.get(&sid), self.ships.get(&st)) else {
            return Vec::new();
        };
        if s.ai.no_jump {
            return Vec::new();
        }
        let v = crate::ai::view::View::new(self);
        let order = v.stars_by_dist(s.star);
        let n = order.len() as i32;
        if n < 2 {
            return Vec::new();
        }
        let period = self.day / self.rules.balance.operations.period;
        let mut idx = plans_si(
            base.seed
                .wrapping_add(self.ai.seed as u32)
                .wrapping_add(period)
                .wrapping_add(1141),
            1,
            n - 1,
        );
        let sector = |z: StarId| self.stars.get(&z).map_or(0, |x| x.ai.constellation);
        let visible = |c: u32| self.sector_open_for(Some(sid), c);
        let side = if dom { SIDE_DOMINATORS } else { SIDE_COALITION };
        let mut used: Vec<u32> = Vec::new();
        let mut out = Vec::new();
        for _ in 0..n - 1 {
            idx = if idx >= n - 1 { 1 } else { idx + 1 };
            let z = order[idx as usize];
            let Some(star) = self.stars.get(&z) else {
                continue;
            };
            let c = star.ai.constellation;
            if star.ai.no_dominators || used.contains(&c) || c == 20 {
                continue;
            }
            let u = ShipRng(
                base.seed
                    .wrapping_add(star.seed as u32)
                    .wrapping_add(period)
                    .wrapping_add(1387),
            )
            .unit();
            if u < self.rules.balance.operations.skip_attack {
                continue;
            }
            let cb_in_sector = self
                .ships
                .values()
                .any(|x| sector(x.star) == c && self.station_kind(x.id) == "CB" && x.is_station());
            if cb_in_sector
                || star.ai.dominion != 0
                || star.ai.control[0] != side
                || star.ai.faction
                || z == base.star
                || !visible(c)
            {
                continue;
            }
            used.push(c);
            let cost = self.war_surcharge(
                self.relocate_cost(sid, st, z) as f64 * self.rules.balance.operations.assault_cost,
            );
            out.push((z, cost));
        }
        out
    }

    /// Цель засады: группы военных операций с кораблями, у которых последняя точка
    /// маршрута — звезда (вида 3), видная и не коалиционная (или со своей фракцией), — наименьший день ожидания точки с
    /// индексом 2 (при равенстве — первая); затем ровно одна военная база в пути — первая по списку звёзд и их кораблей: её звезда годна так же и день раньше — или цели ещё нет. Итог — звезда и день.
    pub fn ambush_target(&self) -> Option<(StarId, i32)> {
        let visible = |c: u32| {
            self.ai
                .constellations
                .iter()
                .any(|k| k.id == c && k.visible)
        };
        let fit = |z: StarId| {
            self.stars.get(&z).is_some_and(|x| {
                visible(x.ai.constellation) && (x.ai.control[0] != SIDE_COALITION || x.ai.faction)
            })
        };
        let mut best: Option<(StarId, i32)> = None;
        for g in &self.ai.groups {
            if g.ships.is_empty() || g.route.len() < self.rules.balance.operations.segments {
                continue;
            }
            let Some(last) = g.route.last().filter(|p| p.kind == 3) else {
                continue;
            };
            if !fit(last.obj) {
                continue;
            }
            let day = g.route[2].wait_day;
            if best.is_none_or(|b| day < b.1) {
                best = Some((last.obj, day));
            }
        }
        let v = crate::ai::view::View::new(self);
        let base = (v.star_ids.iter())
            .flat_map(|&z| self.ships.listed(z))
            .find(|b| crate::ai::stay::base_moves(&v, b));
        if let Some((z, day)) = base.map(|b| b.ai.station_fly_to)
            && (best.is_none() || (fit(z) && best.is_some_and(|b| day < b.1)))
        {
            best = Some((z, day));
        }
        best
    }

    /// Корабль нельзя позвать в набег или засаду: привязан к скрипту при любом состоянии
    /// — и «обычный ИИ», и номер 0 или −1 — или под замком приказов.
    fn script_keeps(&self, x: &Ship) -> bool {
        x.ai.script_absolute != 0 || self.script_bound(x)
    }

    /// Свободные клановые пираты звезды базы (засада): пираты владельца 7, не в гипере, без напарника, не заняты скриптом
    /// ([`World::script_keeps`]).
    pub(crate) fn free_clan_pirates(&self, star: StarId) -> usize {
        self.ships
            .values()
            .filter(|x| {
                x.star == star
                    && !x.hyper
                    && x.look.label == LABEL_PIRATE
                    && x.owner == OWNER_PIRATES
                    && x.ai.partner == 0
                    && !self.script_keeps(x)
            })
            .count()
    }

    /// Пират клана для набега на звезду `target`: «всего» и «доступен».
    fn raid_pirate(&self, x: &Ship, target: StarId) -> (bool, bool) {
        let gear = |k: u8| x.gear.equipment.iter().find(|i| i.kind == k && i.installed);
        let (Some(tank), Some(engine)) = (gear(crate::speed::TANK), gear(crate::speed::ENGINE))
        else {
            return (false, false);
        };
        if x.look.label != LABEL_PIRATE || x.owner != OWNER_PIRATES || x.ai.partner != 0 {
            return (false, false);
        }
        let reach = f64::from(i32::from(tank.cap).min(engine.jump_range()))
            + self.rules.balance.operations.reach;
        if self.star_dist(x.star, target).is_none_or(|d| d > reach) {
            return (false, false);
        }
        let free = !x.ai.absolute
            && !x.hyper
            && x.planet.is_none()
            && x.docked.is_none()
            && !self.script_keeps(x);
        (true, free)
    }

    /// Корабль закрывает звезду-источник набега: владелец 0…5, вид неважен,
    /// стоянка на обитаемой планете и у станции считается. Нет — в гипере, своей фракции скрипта (положение 9), на
    /// необитаемой планете и любой игрок вне обычного космоса (заказчик пристыкован к базе).
    fn raid_blocker(&self, x: &Ship) -> bool {
        let wild = x
            .planet
            .and_then(|p| self.planets.get(&p))
            .is_some_and(|p| p.owner == crate::econ::OWNER_EMPTY);
        let player = x.human || x.player.is_some();
        (0..=5).contains(&x.owner)
            && !x.hyper
            && x.ai.standing != 9
            && !wild
            && !(player && (x.planet.is_some() || x.docked.is_some()))
    }

    /// Звезда-источник набега: пиратская, без своей фракции, без боя, без закрывающих кораблей — и среди воинов её
    /// планет.
    pub(crate) fn raid_source(&self, z: StarId) -> bool {
        let Some(star) = self.stars.get(&z) else {
            return false;
        };
        star.ai.control[0] == SIDE_PIRATES
            && !star.ai.faction
            && !star.ai.battle
            && !self
                .ships
                .values()
                .any(|x| x.star == z && self.raid_blocker(x))
            && !self
                .garrison
                .iter()
                .filter(|(p, _)| self.planets.get(p).is_some_and(|p| p.star == z))
                .flat_map(|(_, w)| w)
                .any(|x| self.raid_blocker(x))
    }

    /// Цель набега: звезда с наибольшим «доступно» (при равенстве — первая) и её «всего», «доступно».
    pub fn raid_target(&self) -> Option<(StarId, usize, usize)> {
        let visible = |c: u32| {
            self.ai
                .constellations
                .iter()
                .any(|k| k.id == c && k.visible)
        };
        let sources: Vec<StarId> = self
            .stars
            .keys()
            .copied()
            .filter(|&z| self.raid_source(z))
            .collect();
        let mut best: Option<(StarId, usize, usize)> = None;
        for (&z, star) in &self.stars {
            let c = star.ai.constellation;
            if c == 20
                || !visible(c)
                || self.star_protected(z)
                || star.ai.control[0] == SIDE_PIRATES
            {
                continue;
            }
            let (mut total, mut free) = (0, 0);
            for x in self.ships.values() {
                if x.star == z || !sources.contains(&x.star) {
                    continue;
                }
                let (t, f) = self.raid_pirate(x, z);
                total += usize::from(t);
                free += usize::from(f);
            }
            if best.is_none_or(|b| free > b.2) {
                best = Some((z, total, free));
            }
        }
        best
    }

    /// Цена строки «в систему»: у недоступной (серой) игра метку `<Cost>` не заменяет, и на экране её нет — «В систему X,
    /// cr».
    fn star_cost(money: i64, cost: i64) -> String {
        if money >= cost {
            yellow(&cost.to_string())
        } else {
            String::new()
        }
    }

    fn plans_series_down(&self) -> bool {
        (8..=10).all(|i| self.plans_turn(i) != 0)
    }

    /// Меню военных планов с текстом `text`.
    fn war_menu(&self, sid: ShipId, st: ShipId, text: &str) -> StationTalk {
        let coalition_down = self.plans_turn(13) != 0;
        let mut items: Vec<(String, Sec)> = Vec::new();
        if !coalition_down {
            items.push((key("PlayerAskAboutRanks"), Sec::Plans(Plans::Ranks)));
            items.push((key("PlayerAskAboutCapture"), Sec::Plans(Plans::Capture)));
        }
        items.push((key("WarOperation.PlayerSend"), Sec::Plans(Plans::Raid)));
        items.push((key("Relocate.PlayerSend"), Sec::Plans(Plans::Relocate)));
        if !coalition_down {
            items.push((key("Ambush.PlayerSend"), Sec::Plans(Plans::Ambush)));
            items.push((key("Assault.PlayerSend"), Sec::Plans(Plans::Assault(false))));
        }
        if !self.plans_series_down() {
            items.push((key("Assault.PlayerSend2"), Sec::Plans(Plans::Assault(true))));
        }
        items.push((key("PlayerNoQuestions"), Sec::Menu));
        let answers = items
            .into_iter()
            .enumerate()
            .map(|(i, (k, sec))| {
                self.section_line(i as u32, &self.fill(sid, st, &self.lines(&k)), Some(sec))
            })
            .collect();
        StationTalk {
            station: st,
            text: self.fill(sid, st, text),
            answers,
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        }
    }

    /// Текст и одно «Далее» к главному меню.
    fn war_to_main(&self, sid: ShipId, st: ShipId, text: &str) -> StationTalk {
        let cont = self.lines("FormRuins.I_Continue");
        StationTalk {
            station: st,
            text: self.fill(sid, st, text),
            answers: vec![self.section_line(0, &cont, Some(Sec::Menu))],
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        }
    }

    /// Обзор войны. В процентах звезда своей фракции входит только в знаменатель.
    pub(crate) fn war_overview(&self, st: ShipId) -> String {
        let all = self.stars.len().max(1) as f64;
        let share = |side: u8| {
            let n = self
                .stars
                .values()
                .filter(|x| x.ai.control[0] == side && !x.ai.faction)
                .count();
            (n as f64 / all * 100.0).round_ties_even() as i64
        };
        let (k, d, p) = (
            share(SIDE_COALITION),
            share(SIDE_DOMINATORS),
            share(SIDE_PIRATES),
        );
        let none_left = !self.stars.values().any(|x| {
            x.ai.constellation != 20 && matches!(x.ai.control[0], SIDE_COALITION | SIDE_DOMINATORS)
        });
        let series_down = self.plans_series_down();
        let coalition_down = self.plans_turn(13) != 0;
        let (branch, kk) = if none_left {
            let b = if series_down && !coalition_down {
                "CoalitionOnly"
            } else if !series_down && coalition_down {
                "KlingOnly"
            } else {
                "KlingAndCoalition"
            };
            (b, "CBAnswerWeControl100Percent")
        } else {
            let b = if d > self.rules.balance.operations.lead * k {
                "KlingOnly"
            } else if self.rules.balance.operations.lead * d < k {
                "CoalitionOnly"
            } else {
                "KlingAndCoalition"
            };
            (b, share_key(p))
        };
        let name = self
            .ships
            .get(&st)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let text = self
            .lines(&key(&format!("WarWithKlingAndCoalition.{branch}.{kk}")))
            .replace("<CB>", &yellow(&name))
            .replace("<Percent>", &crate::talk::yellow(&k.to_string()))
            .replace("<DominatorsPercent>", &super::number(d))
            .replace("<PiratesPercent>", &super::number(p));
        format!(
            "{text}\r\n{}",
            self.lines(&key("WarWithKlingAndCoalition.ExtraTextAboutRanks"))
        )
    }

    /// Шаги военных планов.
    pub(super) fn plans_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        step: &Plans,
    ) -> Option<StationTalk> {
        let money = i64::from(self.ships.get(&sid)?.ai.money);
        let battle = self
            .ships
            .get(&st)
            .and_then(|b| self.stars.get(&b.star))
            .is_some_and(|x| x.ai.battle);
        use super::cb::BaseTrip;
        let trip = match step {
            Plans::Relocate | Plans::RelocateTo(_) => Some(BaseTrip::Relocate),
            Plans::Assault(dom) | Plans::AssaultTo(dom, _) | Plans::AssaultFor(dom, _, _) => {
                Some(BaseTrip::Assault(*dom))
            }
            _ => None,
        };
        if let Some(trip) = trip
            && let Some(t) = self.trip_refusal(sid, self.ships.get(&st)?, trip)
        {
            return Some(self.war_menu(sid, st, &t));
        }
        match step {
            Plans::Overview => {
                if battle {
                    return Some(self.war_to_main(
                        sid,
                        st,
                        &self.lines("FormRuins.CB.GenericRefuseBattle"),
                    ));
                }
                let t = self.war_overview(st);
                Some(self.war_menu(sid, st, &t))
            }
            Plans::Menu => Some(self.war_menu(sid, st, &self.lines(&key("CBAsk")))),
            Plans::Ranks => {
                let name = self
                    .ships
                    .get(&st)
                    .map(|s| s.name.clone())
                    .unwrap_or_default();
                let t = self
                    .lines(&key("CBAnswersAboutRanks"))
                    .replace("<BaseName>", &yellow(&name));
                Some(self.war_menu(sid, st, &t))
            }
            Plans::Capture => {
                let t = self.lines(&key("CBAnswersAboutCapture"));
                let ok = self.lines(&key("PlayerAfterAnswerAboutCapture"));
                Some(StationTalk {
                    station: st,
                    text: self.fill(sid, st, &t),
                    answers: vec![self.section_line(0, &ok, Some(Sec::Plans(Plans::Menu)))],
                    exit: None,
                    planet: None,
                    overlay: None,
                    bind: None,
                    menu: false,
                    background: None,
                    video: None,
                })
            }
            Plans::Raid => {
                if let Some(t) = self.cb_credit(
                    sid,
                    self.rules.balance.operations.raid_rank,
                    0.0,
                    &key("WarOperation.CBRefusePrefix"),
                ) {
                    return Some(self.war_menu(sid, st, &t));
                }
                let price = self.war_surcharge(self.galaxy_money(Size::Huge, 2) as f64);
                let m = super::number(price);
                let t = self
                    .lines(&key("WarOperation.CBAboutWarOperation"))
                    .replace("<Money>", &m);
                let ok = self
                    .lines(&key("WarOperation.PlayerOk"))
                    .replace("<Money>", &m);
                let no = self.lines(&key("WarOperation.PlayerNo"));
                let answers: Vec<TalkLine> = vec![
                    self.section_line(
                        0,
                        &ok,
                        (money >= price).then_some(Sec::Plans(Plans::RaidFor(price))),
                    ),
                    self.section_line(1, &no, Some(Sec::Plans(Plans::RaidNo))),
                ];
                Some(StationTalk {
                    station: st,
                    text: self.fill(sid, st, &t),
                    answers,
                    exit: None,
                    planet: None,
                    overlay: None,
                    bind: None,
                    menu: false,
                    background: None,
                    video: None,
                })
            }
            Plans::RaidNo => {
                Some(self.war_menu(sid, st, &self.lines(&key("WarOperation.CBAfterNo"))))
            }
            Plans::RaidYes | Plans::RaidFor(_) => {
                let price = self.war_surcharge(self.galaxy_money(Size::Huge, 2) as f64);
                if matches!(step, Plans::RaidFor(shown) if *shown != price) {
                    return Some(self.section_taken(sid, st, Sec::Plans(Plans::Raid)));
                }
                if money < price {
                    return None;
                }
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.money = (money - price).max(0) as u32;
                }
                self.station_sound(sid, "Sound.Sell");
                self.raid_main_planet_relation(sid);
                Some(self.raid_launch(sid, st, price))
            }
            Plans::Relocate => {
                let offer = self.relocate_offer(sid, st);
                if offer.is_empty() {
                    return Some(self.war_menu(sid, st, &self.lines(&key("Relocate.CBNoPath"))));
                }
                let mut answers: Vec<TalkLine> = offer
                    .iter()
                    .enumerate()
                    .map(|(i, &(z, cost))| {
                        let t = self
                            .lines(&key("Relocate.ToStar"))
                            .replace("<ToStar>", &yellow(&self.star_name(z)))
                            .replace("<Cost>", &Self::star_cost(money, cost));
                        self.section_line(
                            i as u32,
                            &t,
                            (money >= cost).then_some(Sec::Plans(Plans::RelocateTo(z))),
                        )
                    })
                    .collect();
                answers.push(self.section_line(
                    answers.len() as u32,
                    &self.lines(&key("Relocate.Refuse")),
                    Some(Sec::Plans(Plans::RelocateRefuse)),
                ));
                Some(StationTalk {
                    station: st,
                    text: self.fill(sid, st, &self.lines(&key("Relocate.CBChoseDestination"))),
                    answers,
                    exit: None,
                    planet: None,
                    overlay: None,
                    bind: None,
                    menu: false,
                    background: None,
                    video: None,
                })
            }
            Plans::Ambush | Plans::AmbushYes | Plans::AmbushFor(..) => {
                let base = self.ships.get(&st)?;
                let other = base.ai.station_fly_to.0 != 0
                    || base.order.kind == OrderKind::Teleport
                    || self.under_script(base);
                let (age, home) = (base.ai.station_age, base.star);
                let refuse = if let Some(t) = self.cb_credit(
                    sid,
                    self.rules.balance.operations.ambush_rank,
                    self.rules.balance.operations.ambush,
                    &key("Ambush.CBRefusePrefix"),
                ) {
                    Some(t)
                } else if other {
                    Some(self.lines("FormRuins.CB.GenericRefuseHaveOtherPlans"))
                } else if age < self.rules.balance.operations.age {
                    Some(self.lines(&key("Ambush.CBNoEnergy")))
                } else {
                    None
                };
                if let Some(t) = refuse {
                    return Some(self.war_menu(sid, st, &t));
                }
                let Some((z, day)) = self.ambush_target() else {
                    return Some(self.war_menu(
                        sid,
                        st,
                        &self.lines(&key("Ambush.CBAnswerNoOperations")),
                    ));
                };
                let n = self.day as i32;
                let (zs, ds) = (
                    yellow(&self.star_name(z)),
                    yellow(&self.date_text(i64::from(day))),
                );
                let sub = |t: String| t.replace("<Star>", &zs).replace("<Date>", &ds);
                let busy = self.ships.values().any(|x| {
                    x.is_station() && self.station_kind(x.id) == "CB" && x.ai.station_fly_to.0 == z
                });
                let refuse = if day - n > self.rules.balance.operations.wait {
                    Some("Ambush.CBAnswerNoOperationsSoon")
                } else if busy {
                    Some("Ambush.CBAnswerAmbushAlreadyInProgress")
                } else if self.free_clan_pirates(home) < self.rules.balance.operations.pirates {
                    Some("Ambush.CBAnswerNotEnoughPirates")
                } else {
                    None
                };
                if let Some(k) = refuse {
                    return Some(self.war_menu(sid, st, &sub(self.lines(&key(k)))));
                }
                let price = self.war_surcharge(
                    self.relocate_cost(sid, st, z) as f64
                        * self.rules.balance.operations.ambush_price,
                );
                if matches!(step, Plans::AmbushFor(star, shown) if (*star, *shown) != (z, price)) {
                    return Some(self.section_taken(sid, st, Sec::Plans(Plans::Ambush)));
                }
                if *step != Plans::Ambush {
                    if money < price {
                        return None;
                    }
                    if let Some(s) = self.ships.get_mut(&sid) {
                        s.ai.money = (money - price).max(0) as u32;
                    }
                    self.station_sound(sid, "Sound.Sell");
                    self.cb_credit_spend(sid, self.rules.balance.operations.ambush);
                    let pirate = self
                        .stars
                        .get(&z)
                        .is_some_and(|x| x.ai.control[0] == SIDE_PIRATES);
                    if let Some(b) = self.ships.get_mut(&st) {
                        b.ai.station_age = (b.ai.station_age - self.rules.balance.operations.age)
                            .div_euclid(self.rules.balance.operations.age_div);
                        b.ai.station_fly_to = (
                            z,
                            n + if pirate {
                                self.rules.balance.operations.pirate_delay
                            } else {
                                self.rules.balance.operations.delay
                            },
                        );
                    }
                    self.ai.events.push(crate::aidata::GalaxyEvent {
                        texts: Vec::new(),
                        kind: "PlayerOrdersPirateAmbush".into(),
                        day: n,
                        data: vec![z as i32],
                    });
                    self.script_log.push(format!(
                        "засада базой {st}: игрок {sid} к звезде {z} за {price}"
                    ));
                    let t = self
                        .lines(&key("Ambush.CBAfterOk"))
                        .replace("<ToStar>", &yellow(&self.star_name(z)));
                    return Some(self.war_to_main(sid, st, &t));
                }
                let t = sub(self.lines(&key("Ambush.CBAnswerOperationSoon")))
                    .replace("<Cost>", &crate::talk::yellow(&price.to_string()));
                let answers = vec![
                    self.section_line(
                        0,
                        &self.lines(&key("Ambush.Confirm")),
                        (money >= price).then_some(Sec::Plans(Plans::AmbushFor(z, price))),
                    ),
                    self.section_line(
                        1,
                        &self.lines(&key("Ambush.Refuse")),
                        Some(Sec::Plans(Plans::AmbushRefuse)),
                    ),
                ];
                Some(StationTalk {
                    station: st,
                    text: self.fill(sid, st, &t),
                    answers,
                    exit: None,
                    planet: None,
                    overlay: None,
                    bind: None,
                    menu: false,
                    background: None,
                    video: None,
                })
            }
            Plans::AmbushRefuse => {
                Some(self.war_menu(sid, st, &self.lines(&key("Ambush.CBAfterRefuse"))))
            }
            Plans::Assault(dom) => {
                let offer = self.assault_offer(sid, st, *dom);
                if offer.is_empty() {
                    return Some(self.war_menu(sid, st, &self.lines(&key("Assault.CBNoPath"))));
                }
                let mut answers: Vec<TalkLine> = offer
                    .iter()
                    .enumerate()
                    .map(|(n, &(z, cost))| {
                        let t = self
                            .lines(&key("Assault.ToStar"))
                            .replace("<ToStar>", &yellow(&self.star_name(z)))
                            .replace("<Cost>", &Self::star_cost(money, cost));
                        self.section_line(
                            n as u32,
                            &t,
                            (money >= cost).then_some(Sec::Plans(Plans::AssaultFor(*dom, z, cost))),
                        )
                    })
                    .collect();
                answers.push(self.section_line(
                    answers.len() as u32,
                    &self.lines(&key("Assault.Refuse")),
                    Some(Sec::Plans(Plans::AssaultRefuse(*dom))),
                ));
                Some(StationTalk {
                    station: st,
                    text: self.fill(sid, st, &self.lines(&key("Assault.CBChoseDestination"))),
                    answers,
                    exit: None,
                    planet: None,
                    overlay: None,
                    bind: None,
                    menu: false,
                    background: None,
                    video: None,
                })
            }
            Plans::AssaultRefuse(_) => {
                Some(self.war_menu(sid, st, &self.lines(&key("Assault.CBAfterRefuse"))))
            }
            Plans::AssaultTo(dom, z) | Plans::AssaultFor(dom, z, _) => {
                let offer = self.assault_offer(sid, st, *dom);
                if matches!(step, Plans::AssaultFor(_, _, cost) if !offer.contains(&(*z, *cost))) {
                    return Some(self.section_taken(sid, st, Sec::Plans(Plans::Assault(*dom))));
                }
                let &(_, cost) = offer.iter().find(|o| o.0 == *z)?;
                if money < cost {
                    return None;
                }
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.money = (money - cost).max(0) as u32;
                }
                self.station_sound(sid, "Sound.Sell");
                // Расход кредита у штурма — 1 (проверка — 2 или 3).
                self.cb_credit_spend(sid, 1.0);
                let n = self.day as i32;
                if let Some(b) = self.ships.get_mut(&st) {
                    b.ai.station_age = (b.ai.station_age - self.rules.balance.operations.age)
                        .div_euclid(self.rules.balance.operations.age_div);
                    b.ai.station_fly_to = (*z, n + self.rules.balance.operations.assault_days);
                }
                self.script_log.push(format!(
                    "штурм базой {st}: игрок {sid} к звезде {z} за {cost}"
                ));
                let t = self
                    .lines(&key("Assault.CBAfterConfirm"))
                    .replace("<ToStar>", &yellow(&self.star_name(*z)));
                Some(self.war_to_main(sid, st, &t))
            }
            Plans::RelocateRefuse => {
                Some(self.war_menu(sid, st, &self.lines(&key("Relocate.CBAfterRefuse"))))
            }
            Plans::RelocateTo(z) => {
                let offer = self.relocate_offer(sid, st);
                let &(_, cost) = offer.iter().find(|o| o.0 == *z)?;
                if money < cost {
                    return None;
                }
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.money = (money - cost).max(0) as u32;
                }
                self.station_sound(sid, "Sound.Sell");
                self.cb_credit_spend(sid, self.rules.balance.operations.credit);
                if let Some(b) = self.ships.get_mut(&st) {
                    b.ai.station_age = (b.ai.station_age - self.rules.balance.operations.age)
                        .div_euclid(self.rules.balance.operations.age_div);
                }
                self.station_teleport(st, *z, self.rules.balance.base_trip.travel);
                for x in self.stars.values_mut().filter(|x| x.ai.dominion == st) {
                    x.ai.dominion = 0;
                }
                if let Some(x) = self.stars.get_mut(z) {
                    x.ai.dominion = st;
                }
                self.script_log.push(format!(
                    "перенос базы {st}: игрок {sid} к звезде {z} за {cost}"
                ));
                let t = self
                    .lines(&key("Relocate.CBAfterConfirm"))
                    .replace("<ToStar>", &yellow(&self.star_name(*z)));
                let answers = vec![
                    self.section_line(0, &self.lines(&key("Relocate.ToHangar")), Some(Sec::Hangar)),
                    self.section_line(
                        1,
                        &self.lines(&key("Relocate.IgnoreWarning")),
                        Some(Sec::Menu),
                    ),
                ];
                Some(StationTalk {
                    station: st,
                    text: self.fill(sid, st, &t),
                    answers,
                    exit: None,
                    planet: None,
                    overlay: None,
                    bind: None,
                    menu: false,
                    background: None,
                    video: None,
                })
            }
        }
    }

    /// Главной пиратской планете отношение к игроку +10 обычной прибавкой с обаянием.
    fn raid_main_planet_relation(&mut self, sid: ShipId) {
        let Some(idx) = self.ai.ranger_ids.iter().position(|&r| r == sid) else {
            return;
        };
        let charm = self
            .ships
            .get(&sid)
            .map_or(0, |s| crate::ai::buy::skill_of(self, s, 4));
        let up = if charm > 0 {
            self.rules.balance.operations.reward
                + crate::econ::rd(
                    f64::from(charm)
                        * f64::from(self.rules.balance.operations.reward)
                        * self.rules.balance.operations.charm,
                )
        } else {
            self.rules.balance.operations.reward
        };
        for p in self.planets.values_mut() {
            if p.ai.main_pirate
                && p.owner == OWNER_PIRATES
                && let Some(v) = p.ai.relations.get_mut(idx)
            {
                *v = (i32::from(*v) + up).clamp(0, 100) as u8;
            }
        }
    }

    /// Набег после оплаты: цель, отправка пиратов проходами по списку кораблей звезды, событие
    /// галактики, текст; `<Names>` — полные имена столбцом, без цвета.
    pub(crate) fn raid_launch(&mut self, sid: ShipId, st: ShipId, price: i64) -> StationTalk {
        let rank = self.ships.get(&sid).map_or(0, |s| s.ai.pirate_rank);
        let intro = self.lines(&key("WarOperation.CBAfterOk"));
        let Some((target, total, free)) = self.raid_target().filter(|t| {
            t.1 >= self.rules.balance.operations.total && t.2 >= self.rules.balance.operations.free
        }) else {
            let bad = self.lines(&key("WarOperation.CBAfterOkBad"));
            return self.war_to_main(sid, st, &format!("{intro}\n{bad}"));
        };
        let _ = total;
        let mut n = (usize::from(rank) + self.rules.balance.operations.extra).min(free);
        let order = crate::ai::view::View::new(self).stars_by_dist(target);
        let mut rng = ShipRng(self.ships.get(&st).map_or(0, |b| b.ai.rng));
        let mut names: Vec<String> = Vec::new();
        for _ in 0..self.rules.balance.operations.attempts {
            if n == 0 {
                break;
            }
            for &z in order.iter().filter(|&&z| z != target) {
                if !self.raid_source(z) {
                    continue;
                }
                let ids: Vec<ShipId> = self
                    .ships
                    .listed(z)
                    .into_iter()
                    .filter(|x| self.raid_pirate(x, target) == (true, true))
                    .map(|x| x.id)
                    .collect();
                for id in ids {
                    if rng.int(1, 10) < self.rules.balance.operations.send {
                        // Перегруженному прыжок не ложится: остаётся «доступным» следующему проходу, но посчитан.
                        if self.ships.get(&id).is_some_and(|x| x.speed > 0.0) {
                            crate::ai::galaxy::send_absolute(self, id, target);
                        }
                        if let Some(x) = self.ships.get_mut(&id) {
                            x.ai.pressure += self.rules.balance.operations.pressure;
                        }
                        names.push(self.full_ship_name(id));
                        n = n.saturating_sub(1);
                    }
                }
            }
        }
        if let Some(b) = self.ships.get_mut(&st) {
            b.ai.rng = rng.0;
        }
        self.ai.events.push(crate::aidata::GalaxyEvent {
            texts: Vec::new(),
            kind: "PlayerOrdersPirateRaid".into(),
            day: self.day as i32,
            data: vec![target as i32],
        });
        self.script_log.push(format!(
            "набег: игрок {sid} к звезде {target} за {price}, ушли {}",
            names.len()
        ));
        let sector_name = self.sector_name(target);
        let t = self
            .lines(&key("WarOperation.CBAfterOkGood"))
            .replace("<Names>", &names.join("\r\n"))
            .replace("<Money>", &crate::talk::yellow(&price.to_string()))
            .replace("<StarEnemy>", &yellow(&self.star_name(target)))
            .replace("<SectorEnemy>", &yellow(&sector_name));
        self.war_to_main(sid, st, &format!("{intro}\n{t}"))
    }
}
