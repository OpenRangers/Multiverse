//! Отсутствующий игрок: вне сети или в активности (бой, текстовый квест), пока сутки идут без него. Его
//! корабль сам летит к ближайшей планете своей звезды, где можно сесть, или к ближайшей станции, где можно
//! пристыковаться, и ждёт там; сроки его невыполненных заданий не идут. Зовёт сервер перед каждыми сутками.
//!
//! Корабль с включённым автоботом (мод AutoBot) к причалу не идёт: автобот ведёт его и без хозяина, [`World::autobot_flies`].

use crate::cmd::Command;
use crate::model::OrderKind;
use crate::{PlayerId, World};

/// Причал: планета или станция.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Berth {
    Planet(crate::PlanetId),
    Station(crate::ShipId),
}

impl World {
    /// Участники идущего текстового квеста: квест держит сутки только их ([`World::player_ready`]);
    /// `None` — все игроки (принудительное участие).
    pub fn tq_set_members(&mut self, members: Option<Vec<PlayerId>>) {
        if let Some(r) = self.tq_run.as_mut() {
            r.members = members;
        }
    }

    /// Участники идущего квеста, какими их запомнил мир; `None` — все или ещё не выбраны.
    pub fn tq_members(&self) -> Option<Vec<PlayerId>> {
        self.tq_run.as_ref()?.members.clone()
    }

    /// Игрок `p` — в идущем текстовом квесте: его «готов» сутки не запускает.
    pub fn tq_holds(&self, p: PlayerId) -> bool {
        self.tq_run
            .as_ref()
            .is_some_and(|r| r.members.as_ref().is_none_or(|m| m.contains(&p)))
    }

    /// Игрок снова в партии, но его планетный квест ждёт общего слота.
    /// Участником чужого квеста это его не делает.
    pub(crate) fn tq_waiting(&self, p: PlayerId) -> bool {
        self.tq_parked
            .iter()
            .any(|r| r.owner == p && r.from != 0 && !r.prison && r.script.is_none())
    }

    /// У игрока корабля `s` открыт экран текстового квеста — идущего (он участник) или своего тюремного:
    /// сутки не стоянка, а задание вида 2 с целью на его планете по сроку не проваливается. Игрок не в сети экрана не
    /// видит (список сети пуст — сервера нет, в сети все).
    pub(crate) fn quest_screen_open(&self, s: &crate::Ship) -> bool {
        s.player.is_some_and(|p| {
            (self.online.is_empty() || self.online.contains(&p))
                && (self.tq_holds(p) || self.tq_waiting(p) || self.in_prison_quest(p))
        })
    }

    /// Корабли игроков с открытым экраном текстового квеста.
    pub(crate) fn questing_ships(&self) -> Vec<crate::ShipId> {
        self.players
            .values()
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|s| self.quest_screen_open(s))
            .map(|s| s.id)
            .collect()
    }

    /// Сутки мира идут, пока игроки в основной игре, а участники текстового квеста — в нём: сейв во время
    /// тюремного квеста — текущий мир, а не мир до ареста (иначе загрузка отняла бы у остальных их сутки).
    pub fn tq_others_played(&mut self) {
        if let Some(r) = self.tq_run.as_mut() {
            r.others_played = true;
        }
    }

    /// Сутки идут без игроков `away`: сроки невыполненных заданий каждого — на сутки позже; корабль (не
    /// погибший, не в тюрьме, не в гиперпрыжке, не на планете, не у станции и ещё не летящий садиться) — приказ сесть
    /// на ближайшую планету или пристыковаться к ближайшей станции своей звезды; закрытая планета или станция — следующая
    /// по расстоянию; планета, где корабль ждёт тюрьма, — не причал; нет ни одного — корабль
    /// остаётся в космосе. Сроки стоят и у погибшего. Под автоботом — летит, куда ведёт автобот; погибшему под ним, пока
    /// хозяина нет в сети, «Далее» нажимать некому: он воскресает сам (капсулу, которую могут довезти, сперва ждёт).
    pub fn hold_away(&mut self, away: &[PlayerId]) {
        self.guard_away(away, true);
    }

    /// В стазисе дата не сменилась. Срок уже продлён, но кораблю
    /// может снова понадобиться приказ на посадку в этом ходу.
    pub fn guard_away(&mut self, away: &[PlayerId], extend: bool) {
        for &p in away {
            let Some(pl) = self.players.get(&p) else {
                continue;
            };
            let (sid, dead) = (pl.ship, pl.dead.is_some());
            let bot = self.autobot_flies(p);
            let Some(s) = self.ships.get_mut(&sid) else {
                continue;
            };
            // Сроки — до проверки гибели: погибший, который вышел из партии, тоже отсутствует.
            if extend {
                for q in s.ai.quests.iter_mut().filter(|q| !q.done) {
                    q.deadline = q.deadline.saturating_add(1);
                }
            }
            if dead {
                if bot && self.absent(sid) {
                    let _ = self.apply(p, &Command::Respawn);
                }
                continue;
            }
            let s = &self.ships[&sid];
            if bot
                || s.ai.in_prison
                || s.hyper
                || s.planet.is_some()
                || s.docked.is_some()
                || s.order.kind == OrderKind::Land
            {
                continue;
            }
            for b in self.berths_by_distance(sid) {
                let cmd = match b {
                    Berth::Planet(planet) if self.planet_arrests(sid, planet) => continue,
                    Berth::Planet(planet) => Command::Land { planet },
                    Berth::Station(station) => Command::Dock {
                        station,
                        x: 0.0,
                        y: 0.0,
                    },
                };
                if self.apply(p, &cmd).is_ok() {
                    break;
                }
            }
        }
    }

    /// На планете `planet` корабль `sid` ждёт тюрьма: видимое отношение ниже порога ареста, и
    /// планета не главная пиратская. Необитаемая — 100.
    fn planet_arrests(&self, sid: crate::ShipId, planet: crate::PlanetId) -> bool {
        let (Some(s), Some(p)) = (self.ships.get(&sid), self.planets.get(&planet)) else {
            return false;
        };
        let v = crate::ai::view::View::new(self);
        !p.ai.main_pirate
            && crate::ai::ranger::planet_relation(&v, p, s) < self.rules.balance.authority.arrest
    }

    /// Хозяина корабля `ship` нет в сети (список сети пуст — сервера нет, в сети все).
    pub(crate) fn absent(&self, ship: crate::ShipId) -> bool {
        !self.online.is_empty()
            && (self.players.values()).any(|p| p.ship == ship && !self.online.contains(&p.id))
    }

    /// Планеты и станции звезды корабля `sid` по расстоянию от него (равные — по номеру).
    fn berths_by_distance(&self, sid: crate::ShipId) -> Vec<Berth> {
        let Some(s) = self.ships.get(&sid) else {
            return Vec::new();
        };
        let d2 = |x: f64, y: f64| (x - s.x).powi(2) + (y - s.y).powi(2);
        let mut v: Vec<(f64, u8, u32, Berth)> = self
            .planets
            .iter()
            .filter(|(_, pl)| pl.star == s.star)
            .map(|(&id, pl)| {
                let (x, y) = pl.pos_at(0.0);
                (d2(x, y), 0, id, Berth::Planet(id))
            })
            .chain(
                self.ships
                    .iter()
                    .filter(|&(&id, st)| {
                        id != sid && st.star == s.star && st.is_station() && self.dockable(id)
                    })
                    .map(|(&id, st)| (d2(st.x, st.y), 1, id, Berth::Station(id))),
            )
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        v.into_iter().map(|x| x.3).collect()
    }
}

impl crate::Ship {
    /// Сутки корабля игрока: счётчик «дней в доке подряд» — +1 на планете и у станции, 0 в полёте и в сутки с открытым
    /// экраном текстового квеста `quest`.
    pub(crate) fn stay_day(&mut self, quest: bool) {
        let docked = self.planet.is_some() || self.docked.is_some();
        self.ai.days_docked = if docked && !quest {
            self.ai.days_docked.saturating_add(1)
        } else {
            0
        };
    }
}
