//! Военная база: «Я хочу лететь с вами в систему …» — анабиозная камера,
//! «поехали» (игрок остаётся пристыкованным, сутки идут сами до прилёта базы), «нет», разговор по прилёте.
//!
//! Фон анабиозной камеры — `Bm.FormRuins.2WBbg2` (как у фонов всех станций, с «2»): у камеры и у разговора прилёта.
//!
//! Управление перелётом: видео перелёта — дело клиента (в разговоре мира его нет); «поехали»
//! заканчивает разговор переходом в ангар, игрок считается готовым к суткам, пока база в пути.

use super::menu::Sec;
use super::{Act, StationTalk, TalkLine, yellow};
use crate::ai::view::{LABEL_DOMINATOR, SIDE_DOMINATORS};
use crate::econ::rd;
use crate::model::*;

/// Фон анабиозной камеры.
const CHAMBER_BG: &str = "Bm.FormRuins.2WBbg2";
/// Видео перелёта военной базы и пиратского клана.
const WB_VIDEO: &str = "FormRuins.WB.HyperJumpVideo";
const CB_VIDEO: &str = "FormRuins.CB.HyperJumpVideo";

fn key(n: &str) -> String {
    format!("FormRuins.WB.FlyToEnemy.{n}")
}

impl World {
    /// Цель полёта базы `st` в другой звезде (строка «лететь к врагу» и добавка приветствия): звезда и день вылета.
    pub(crate) fn wb_fly_target(&self, st: ShipId) -> Option<(StarId, i32)> {
        let b = self.ships.get(&st)?;
        let (z, day) = b.ai.station_fly_to;
        (b.is_station() && self.station_kind(st) == "WB" && z != 0 && z != b.star)
            .then_some((z, day))
    }

    /// Звезда станции под доминаторами.
    pub(crate) fn wb_under_dominators(&self, st: ShipId) -> bool {
        self.ships
            .get(&st)
            .and_then(|b| self.stars.get(&b.star))
            .is_some_and(|s| s.ai.control[0] == SIDE_DOMINATORS)
    }

    /// Подстановки полёта: `<StarEnemy>`, `<Date>` жёлтым.
    pub(crate) fn wb_fly_fill(&self, st: ShipId, text: &str) -> String {
        let Some((z, day)) = self.wb_fly_target(st) else {
            return text.to_string();
        };
        text.replace("<StarEnemy>", &yellow(&self.star_name(z)))
            .replace("<Date>", &yellow(&self.date_text(i64::from(day))))
    }

    /// Игрок летит с базой (`wb_ride`), и база ещё в пути: он готов к суткам без нажатий.
    pub fn wb_riding(&self, sid: ShipId) -> bool {
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        let b = s.ai.wb_ride.0;
        b != 0 && s.docked == Some(b) && self.ships.get(&b).is_some_and(wb_en_route)
    }

    /// Шаги раздела «лететь к врагу».
    pub(super) fn wb_fly_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let talk = |w: &World, text: String, answers: Vec<TalkLine>| StationTalk {
            station: st,
            text: w.wb_fly_fill(st, &w.fill(sid, st, &text)),
            answers,
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        };
        let line = |w: &World, id: u32, n: &str, sec: Sec| {
            w.section_line(id, &w.lines(&key(n)), Some(sec))
        };
        match sec {
            Sec::Fly => {
                self.wb_fly_target(st)?;
                let a = vec![line(self, 0, "PlayerToChamber", Sec::FlyChamber)];
                Some(talk(self, self.lines(&key("WBToChamber")), a))
            }
            Sec::FlyChamber => {
                self.wb_fly_target(st)?;
                let a = vec![
                    line(self, 0, "PlayerFly", Sec::FlyGo),
                    line(self, 1, "PlayerNotFly", Sec::FlyNo),
                ];
                // Анабиозная камера — свой фон; «нет» — фон обратно.
                Some(StationTalk {
                    background: Some(CHAMBER_BG.into()),
                    ..talk(self, self.lines(&key("WBInChamber")), a)
                })
            }
            Sec::FlyNo => {
                let cont = self.lines("FormRuins.I_Continue");
                let a = vec![self.section_line(0, &cont, Some(Sec::Menu))];
                Some(talk(self, self.lines(&key("WBAfterNotFly")), a))
            }
            Sec::FlyGo => {
                // Цель уже снята (база ушла или прилетела) — меню.
                self.wb_fly_target(st)?;
                self.wb_ride_start(sid, st);
                Some(self.hyper_jump_talk(st))
            }
            Sec::FlyUp(from) => {
                let b = self.ships.get(&st)?;
                let here = b.star;
                let dist = self.star_dist(*from, here).map_or(0, rd);
                let mut doms: Vec<&Ship> = self
                    .ships
                    .values()
                    .filter(|s| s.star == here && s.look.label == LABEL_DOMINATOR && !s.in_hyper())
                    .collect();
                doms.sort_by_key(|s| s.list_pos);
                let names: Vec<String> = doms.iter().map(|s| s.name.clone()).collect();
                let text = self
                    .lines(&key("WBStarEnemyInfo"))
                    .replace("<N>", &yellow(&dist.to_string()))
                    .replace("<Star>", &yellow(&self.star_name(here)))
                    .replace("<Ships>", &yellow(&names.join(", ")));
                // Главного меню базы в этом разговоре нет.
                let a = vec![
                    line(self, 0, "PlayerHangar", Sec::Hangar),
                    line(self, 1, "PlayerQuestions", Sec::FlyAsk),
                ];
                Some(talk(self, text, a))
            }
            Sec::FlyAsk => {
                let a = vec![line(self, 0, "PlayerHangar", Sec::Hangar)];
                Some(talk(self, self.lines(&key("WBAfterQuestions")), a))
            }
            _ => None,
        }
    }

    /// Видна ли у портрета вторая картинка стола `Table2`: в анабиозной камере до ответа и на
    /// сводке о звезде с её вопросами; отказ лететь и разговор прилёта — обычный стол.
    pub fn second_table(&self, t: &StationTalk) -> bool {
        let has = |sec: &Sec| t.answers.iter().any(|l| l.act == Act::Section(sec.clone()));
        t.planet.is_none()
            && self.station_kind(t.station) == "WB"
            && (has(&Sec::FlyGo) || has(&Sec::FlyAsk) || t.answers.len() == 1 && has(&Sec::Hangar))
    }

    /// Экран перелёта: выход `hyperjump` с видео базы — клиент показывает видео, затем
    /// полосу загрузки, пока сутки идут без нажатий до прилёта.
    pub(crate) fn hyper_jump_talk(&self, st: ShipId) -> StationTalk {
        let cb = self.station_kind(st) == "CB";
        StationTalk {
            station: st,
            exit: Some("hyperjump".into()),
            video: Some(if cb { CB_VIDEO } else { WB_VIDEO }.into()),
            ..StationTalk::default()
        }
    }

    /// «Поехали»: игрок остаётся у базы и летит с ней. Экран перелёта открывается раньше суток — глобальный запуск со
    /// входом 2, якорь — прежняя звезда.
    pub(crate) fn wb_ride_start(&mut self, sid: ShipId, st: ShipId) {
        let from = self.ships.get(&st).map_or(0, |b| b.star);
        let mut fresh = false;
        if let Some(s) = self.ships.get_mut(&sid) {
            fresh = s.ai.wb_ride != (st, from);
            s.ai.wb_ride = (st, from);
        }
        if fresh {
            self.player_launch(sid, from, 2, None);
        }
    }

    /// Конец суток галактики: летевшие с базой игроки, чья база пришла (звезда полёта снята, не в гипере, без
    /// телепорта), получают разговор прилёта (`WBInStarEnemy` → «Встать»); отстыкованные — полёт снят.
    pub fn wb_ride_day(&mut self) {
        let players: Vec<(PlayerId, ShipId)> =
            self.players.values().map(|p| (p.id, p.ship)).collect();
        for (pid, sid) in players {
            let Some(s) = self.ships.get(&sid) else {
                continue;
            };
            let (b, from) = s.ai.wb_ride;
            if b == 0 {
                continue;
            }
            let docked = s.docked == Some(b);
            let base = self.ships.get(&b).map(wb_en_route);
            if docked && base == Some(true) {
                continue;
            }
            if let Some(s) = self.ships.get_mut(&sid) {
                s.ai.wb_ride = (0, 0);
            }
            if !docked || base.is_none() {
                continue;
            }
            // Станция открывается сама — «первое» открытие места: сетка снята при отлёте.
            self.first_visit_launch(sid, None);
            // Прилёт с базой `CB` — главное меню станции, не разговор прилёта.
            if self.station_kind(b) == "CB" {
                let menu = self.station_build(sid, b, None);
                self.set_talk(pid, menu);
                continue;
            }
            let up = self.section_line(0, &self.lines(&key("PlayerUp")), Some(Sec::FlyUp(from)));
            let talk = StationTalk {
                station: b,
                text: self.fill(sid, b, &self.lines(&key("WBInStarEnemy"))),
                answers: vec![up],
                exit: None,
                planet: None,
                overlay: None,
                bind: None,
                menu: false,
                // Разговор прилёта — ещё в камере; после «Встать» (`PlayerUp`) — обычный фон.
                background: Some(CHAMBER_BG.into()),
                video: None,
            };
            if let Some(p) = self.players.get_mut(&pid) {
                p.station = Some(talk);
            }
        }
    }

    /// Сутки начались без «конца хода» игрока — непрерывные ходы, таймер хода, `Shift`: выбор
    /// «взлёт или перелёт с базой» делается здесь. Кто не в игре (не в сети или в бою и квесте), остаётся у причала, как
    /// прежде.
    pub(crate) fn wb_departures(&mut self) {
        let here: Vec<ShipId> = (self.players.values())
            .filter(|p| p.dead.is_none() && !self.busy.contains(&p.id) && !self.absent(p.ship))
            .map(|p| p.ship)
            .filter(|id| (self.ships.get(id)).is_some_and(|s| s.order.kind != OrderKind::TakeOff))
            .filter(|id| !self.locked_takeoff(*id))
            .collect();
        for sid in here {
            self.wb_depart_choice(sid);
        }
    }

    /// Начнут ли сутки вынужденный взлёт корабля `id` с улетающей базы ([`Self::wb_departures`]).
    pub(crate) fn wb_forced_takeoff(&self, id: ShipId) -> bool {
        let Some(s) = self.ships.get(&id) else {
            return false;
        };
        let Some(st) = s.docked else {
            return false;
        };
        (self.players.values())
            .any(|p| p.ship == id && p.dead.is_none() && !self.busy.contains(&p.id))
            && !self.absent(id)
            && s.planet.is_none()
            && s.ai.wb_ride.0 == 0
            && s.speed > 0.0
            && !self.cb_departing(st)
            && (self.wb_fly_target(st)).is_some_and(|(_, d)| i64::from(d) <= i64::from(self.day))
    }

    /// «Конец хода» игрока в ангаре базы в день вылета: скорость ≤ 0 — летит с базой,
    /// иначе взлёт. `true` — решение принято.
    pub fn wb_depart_choice(&mut self, sid: ShipId) -> bool {
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        if s.ai.wb_ride.0 != 0 || s.planet.is_some() {
            return false;
        }
        let Some(st) = s.docked else {
            return false;
        };
        if self.cb_departing(st) {
            self.wb_ride_start(sid, st);
            let t = self.hyper_jump_talk(st);
            if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
                p.station = Some(t);
            }
            return true;
        }
        let Some((_, day)) = self.wb_fly_target(st) else {
            return false;
        };
        if i64::from(day) > i64::from(self.day) {
            return false;
        }
        if s.speed <= 0.0 {
            self.wb_ride_start(sid, st);
            // Тот же экран перелёта, что у «поехали».
            let t = self.hyper_jump_talk(st);
            if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
                p.station = Some(t);
            }
        } else {
            // Вынужденный взлёт — с автосейвом перед ним; улетающий с базой его не пишет.
            if let Some(p) = self.player_of_ship(sid) {
                self.autosave_before(p, false);
            }
            let order = Order {
                kind: OrderKind::TakeOff,
                ..Order::none()
            };
            // Под замком приказов скрипта приказ не принят, а всё прочее идёт, как при взлёте.
            if !self.give_order(sid, order)
                && self
                    .ships
                    .get(&sid)
                    .is_some_and(|s| s.ai.script_absolute != 0)
                && let Some(p) = self.players.values_mut().find(|p| p.ship == sid)
            {
                p.locked_takeoff = true;
            }
        }
        true
    }
}

impl World {
    /// Игрок у базы `CB`, когда база уходит: конец хода ведёт на экран перелёта,
    /// если у базы приказ 7 с `d` > 0 и она ещё не в гипере (перенос из военных планов) или у неё звезда перелёта не
    /// эта и день перелёта уже настал (поход, засада, штурм). Скорость игрока у `CB` не проверяется.
    pub(crate) fn cb_departing(&self, st: ShipId) -> bool {
        let Some(b) = self.ships.get(&st) else {
            return false;
        };
        if !b.is_station() || self.station_kind(st) != "CB" {
            return false;
        }
        let ordered = b.order.kind == OrderKind::Teleport && b.order.state > 0 && !b.hyper;
        let (z, day) = b.ai.station_fly_to;
        let trip = z != 0 && z != b.star && i64::from(day) <= i64::from(self.day);
        ordered || trip
    }
}

/// База в пути: звезда полёта задана и не её, или приказ «телепорт», или в гипере.
fn wb_en_route(b: &Ship) -> bool {
    let z = b.ai.station_fly_to.0;
    (z != 0 && z != b.star) || b.order.kind == OrderKind::Teleport || b.hyper
}
