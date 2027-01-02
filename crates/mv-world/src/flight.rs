use std::collections::{BTreeMap, BTreeSet};

use crate::model::*;
use crate::plan::{Ctx, End};
use crate::sim::STEPS_PLAYER_STAR;
use mv_film::{EventKind, Film};

/// Что мир помнит с начала суток для решения после них.
pub(crate) struct FlightStart {
    /// Игроки, готовые к этим суткам (явным концом хода или перелётом), кроме «конца хода без продолжения».
    ready: BTreeSet<PlayerId>,
    /// Корабли игроков, у которых в шагах этих суток сломалось надетое снаряжение.
    broken: BTreeSet<ShipId>,
    /// Игроки с явным концом хода (активность плёнки — с 0) и оценка пути `E` в начале суток.
    manual: BTreeSet<PlayerId>,
    eta: BTreeMap<PlayerId, f64>,
    /// Якорь камеры плёнки по приказу в начале суток, место корабля в начале суток и «был в гипере».
    anchor: BTreeMap<PlayerId, FilmAnchor>,
}

/// Якорь камеры плёнки в начале суток.
#[derive(Clone, Copy)]
struct FilmAnchor {
    /// Точка приказа или место цели.
    at: (f64, f64),
    /// Двигать обязательно.
    must: bool,
    /// Цель, за которой якорь едет: (0, планета) или (1, корабль).
    to: Option<(u8, u32)>,
    /// Место корабля.
    start: (f64, f64),
    hyper: bool,
}

fn next_act_with(cfg: &crate::balance::Voyage, prev: u8, e: f64) -> u8 {
    match prev {
        0 if e >= cfg.first => 1,
        1 if e >= cfg.second => 2,
        2 if e <= cfg.second => 1,
        p => p.min(2),
    }
}

/// Надетые исправные предметы корабля: снаряжение и артефакты.
fn sound(s: &Ship) -> BTreeSet<u32> {
    (s.gear.equipment.iter().chain(&s.gear.artifacts))
        .filter(|i| i.installed && !i.broken)
        .map(|i| i.id)
        .collect()
}

impl FlightStart {
    /// После шагов суток звезды: у кого из `before` сломалось то, что перед ними было надето и исправно.
    /// Суточный износ, поломка дроида при лечении и ненадетое сюда не попадают.
    pub(crate) fn note_broken(&mut self, w: &World, before: &[(ShipId, BTreeSet<u32>)]) {
        for (id, had) in before {
            if w.ships.get(id).is_some_and(|s| {
                (s.gear.equipment.iter().chain(&s.gear.artifacts))
                    .any(|i| i.broken && had.contains(&i.id))
            }) {
                self.broken.insert(*id);
            }
        }
    }
}

/// Точка корабля `sid` в сутки прихода: после дыры — точка выхода, после гипера —
/// конец пути прихода `end`.
fn arrival(films: &BTreeMap<StarId, Film>, sid: ShipId, end: (f64, f64)) -> (f64, f64) {
    films
        .values()
        .filter(|f| {
            f.events
                .iter()
                .any(|e| matches!(e.kind, EventKind::HoleOut { ship, .. } if ship == sid))
        })
        .find_map(|f| f.ships.iter().find(|t| t.id == sid)?.keys.first())
        .map_or(end, |k| (f64::from(k.x), f64::from(k.y)))
}

/// Корабль `sid` подобрал предмет за сутки — перелёт прерван.
fn picked(films: &BTreeMap<StarId, Film>, sid: ShipId) -> bool {
    films
        .values()
        .flat_map(|f| &f.events)
        .any(|e| matches!(e.kind, EventKind::ItemTaken { ship, .. } if ship == sid))
}

impl World {
    /// Отметка «бой с игроком» звезды `star` от скрипта или её сброс перед шагами движения: флаг звезды и
    /// отметки кораблей игроков в ней.
    pub(crate) fn mark_fought(&mut self, star: StarId, on: bool) {
        self.script_film_flags.entry(star).or_default()[0] = on;
        let here: Vec<ShipId> = (self.ships.in_star(star))
            .filter(|s| self.is_player_ship(s))
            .map(|s| s.id)
            .collect();
        for id in here {
            if on {
                self.fought.insert(id);
            } else {
                self.fought.remove(&id);
            }
        }
    }

    /// Надетое исправное у кораблей игроков звезды `star` перед шагами её суток — для [`FlightStart::note_broken`].
    pub(crate) fn sound_gear(&self, star: StarId) -> Vec<(ShipId, BTreeSet<u32>)> {
        (self.players.values())
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|s| s.star == star)
            .map(|s| (s.id, sound(s)))
            .collect()
    }

    /// Начало суток: кто готов.
    pub(crate) fn flight_start(&self) -> FlightStart {
        let ready = self
            .players
            .values()
            .filter(|p| (p.ready || p.auto || self.continuous_turn.contains(&p.id)) && !p.one_day)
            .map(|p| p.id)
            .collect();
        let manual = self
            .players
            .values()
            .filter(|p| p.ready)
            .map(|p| p.id)
            .collect();
        let eta = self
            .players
            .values()
            .map(|p| (p.id, self.eta_days(p.ship)))
            .collect();
        let anchor = self
            .players
            .values()
            .filter_map(|p| Some((p.id, self.film_anchor(p.ship)?)))
            .collect();
        FlightStart {
            ready,
            broken: BTreeSet::new(),
            manual,
            eta,
            anchor,
        }
    }

    /// Якорь камеры плёнки по приказу в начале суток: «лететь» и полёт к
    /// дыре — точка приказа, «следовать» и ожидающая цель — цель, посадка — цель (все — «двигать обязательно»; за целью
    /// якорь едет); полёт к точке ухода в прыжок — точка приказа без «обязательно»; иначе — место корабля. Дошёл в эти
    /// сутки — правит [`World::flight_day`].
    fn film_anchor(&self, sid: ShipId) -> Option<FilmAnchor> {
        let s = self.ships.get(&sid)?;
        let start = (s.x, s.y);
        let ship = |id: ShipId| match self.target_at(id) {
            Some(at) => (at, true, Some(self.anchor_carrier(id))),
            None => (start, true, None),
        };
        let point = (s.order.x, s.order.y);
        let (at, must, to) = if let Some(&t) = self.follow_targets.get(&sid) {
            ship(t)
        } else {
            match s.order.kind {
                OrderKind::Fly | OrderKind::Hole => (point, true, None),
                OrderKind::Follow => ship(s.order.obj),
                OrderKind::Land if s.order.obj & OBJ_SHIP_BIT != 0 => {
                    ship(s.order.obj & !OBJ_SHIP_BIT)
                }
                OrderKind::Land => match self.planets.get(&s.order.obj) {
                    Some(p) => (p.pos_at(0.0), true, Some((0, s.order.obj))),
                    None => (start, true, None),
                },
                OrderKind::Jump => (point, false, None),
                _ => (start, false, None),
            }
        };
        Some(FilmAnchor {
            at,
            must,
            to,
            start,
            hyper: s.hyper,
        })
    }

    /// За кем едет якорь-цель `id`: севший стоит с
    /// планетой, пристыкованный — с хозяином, своей дорожки в плёнке у них нет; взлетающий в эти сутки — сам.
    fn anchor_carrier(&self, id: ShipId) -> (u8, u32) {
        let up = |s: &Ship| s.order.kind == OrderKind::TakeOff;
        let Some(t) = self.ships.get(&id).filter(|t| !up(t)) else {
            return (1, id);
        };
        let t = t.docked.and_then(|h| self.ships.get(&h)).unwrap_or(t);
        match t.planet.filter(|_| !up(t)) {
            Some(p) => (0, p),
            None => (1, t.id),
        }
    }

    /// Место корабля-цели: на планете — точка планеты в начале суток, у станции — место хозяина: свои `x`, `y` севшего остаются там, где он сел, а планета уходит.
    fn target_at(&self, id: ShipId) -> Option<(f64, f64)> {
        let t = self.ships.get(&id)?;
        let t = t.docked.and_then(|h| self.ships.get(&h)).unwrap_or(t);
        Some(match t.planet.and_then(|p| self.planets.get(&p)) {
            Some(p) => p.pos_at(0.0),
            None => (t.x, t.y),
        })
    }

    /// Оценка пути `E`: расстояние до цели / (скорость + 1). Цель — точка приказа «лететь», «прыжок», «в дыру»;
    /// планета или станция посадки; корабль, за которым следовать (и ожидающая цель следования). Взлёт, нет приказа,
    /// прочее — 0.
    fn eta_days(&self, sid: ShipId) -> f64 {
        let Some(s) = self.ships.get(&sid) else {
            return 0.0;
        };
        let ship_at = |id: ShipId| self.target_at(id);
        let target = if let Some(&t) = self.follow_targets.get(&sid) {
            ship_at(t)
        } else {
            match s.order.kind {
                OrderKind::Fly | OrderKind::Jump | OrderKind::Hole => Some((s.order.x, s.order.y)),
                OrderKind::Land if s.order.obj & OBJ_SHIP_BIT != 0 => {
                    ship_at(s.order.obj & !OBJ_SHIP_BIT)
                }
                OrderKind::Land => self.planets.get(&s.order.obj).map(|p| p.pos_at(0.0)),
                OrderKind::Follow => ship_at(s.order.obj),
                _ => None,
            }
        };
        target.map_or(0.0, |t| crate::path::dist((s.x, s.y), t) / (s.speed + 1.0))
    }

    /// После суток: каждому игроку — продолжать ли перелёт. `films` — плёнки суток (подбор, выход из дыры),
    /// `burner_off` — корабли, у которых износ двигателя снял форсаж (перелёт прерван). Игрок, не готовый к этим
    /// суткам (их посчитал таймер хода), перелёт не продолжает.
    pub(crate) fn flight_day(
        &mut self,
        st: &FlightStart,
        films: &BTreeMap<StarId, Film>,
        burner_off: &[ShipId],
    ) {
        let ids: Vec<(PlayerId, ShipId)> = self.players.values().map(|p| (p.id, p.ship)).collect();
        for (p, sid) in ids {
            let go = st.ready.contains(&p) && self.flight_goes(st, films, burner_off, p, sid);
            // Темп плёнки: бой — 0 и 0, прошлая не меняется; иначе от прошлой (явный конец хода — 0) к новой по
            // оценке пути; прерванный или кончившийся перелёт — `E = 0`.
            let fight = self.fought.contains(&sid);
            let e = if go {
                st.eta.get(&p).copied().unwrap_or(0.0)
            } else {
                0.0
            };
            // Якорь камеры: долетевшая посадка и уход в прыжок или дыру в эти сутки — место корабля в начале суток, без
            // «обязательно»; приход из гипера или дыры — точка прихода, тоже без него: камера стоит весь день.
            let now = self.ships.get(&sid).map(|s| {
                (
                    s.planet.is_some() || s.docked.is_some(),
                    s.hyper,
                    (s.x, s.y),
                )
            });
            let anchor = st.anchor.get(&p).map(|a| match now {
                Some((_, false, end)) if a.hyper => ((arrival(films, sid, end), false), None),
                Some((true, ..)) => ((a.start, false), None),
                Some((_, true, _)) if !a.hyper => ((a.start, false), None),
                _ => ((a.at, a.must), a.to),
            });
            if let Some(pl) = self.players.get_mut(&p) {
                pl.day_anchor = anchor.map(|a| a.0);
                pl.day_anchor_to = anchor.and_then(|a| a.1);
                pl.auto = go;
                let prev = if st.manual.contains(&p) {
                    0
                } else {
                    pl.film_act
                };
                if fight {
                    pl.film_act = prev;
                    pl.day_act = [0, 0];
                } else {
                    let a1 = next_act_with(&self.rules.balance.voyage, prev, e);
                    pl.day_act = [prev, a1];
                    pl.film_act = a1;
                }
            }
        }
    }

    fn flight_goes(
        &mut self,
        st: &FlightStart,
        films: &BTreeMap<StarId, Film>,
        burner_off: &[ShipId],
        p: PlayerId,
        sid: ShipId,
    ) -> bool {
        if self.players.get(&p).is_none_or(|pl| pl.dead.is_some()) {
            return false;
        }
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        // В гипере сутки до прихода ведёт экран перелёта сам.
        if s.hyper {
            return true;
        }
        if s.planet.is_some() || s.docked.is_some() {
            return false;
        }
        let flags = self
            .script_film_flags
            .get(&s.star)
            .copied()
            .unwrap_or_default();
        if flags[2] {
            return true;
        }
        // Прыжок через дыру, подсказки 18 ещё не было: подсказка. Перелёт она не держит: игра
        // решает дважды за плёнку, первое «нет» уходит на показ, второе — уже «да».
        if s.order.kind == OrderKind::Hole {
            self.give_tip(sid, 18);
        }
        // В шагах этих суток сломалось надетое снаряжение.
        if st.broken.contains(&sid) {
            return false;
        }
        let s = &self.ships[&sid];
        let interrupted = flags[1] || burner_off.contains(&sid) || picked(films, sid);
        // Ожидающая цель следования: идём, пока перелёт не прерван и корпус не ниже 25 %.
        if self.follow_targets.contains_key(&sid) {
            return !interrupted && !crate::joint::hull_low(s, self.rules.balance.voyage.hull);
        }
        // Путь на следующие сутки строится до прочих проверок: точка приказа прыжка у края меняется и тогда, когда
        // перелёт встаёт.
        self.renew_jump_point(sid);
        if interrupted || self.fought.contains(&sid) {
            return false;
        }
        let s = &self.ships[&sid];
        let me = (s.x, s.y);
        match s.order.kind {
            OrderKind::Fly
                if crate::path::dist2(me, (s.order.x, s.order.y))
                    <= self.rules.balance.voyage.near_squared =>
            {
                false
            }
            // За игроком летим по его готовности, пока он в космосе этой звезды.
            // За NPC в космосе — до радиуса слежения, пока за сутки есть сближение.
            // При посадке, стыковке и телепорте внутри звезды сравниваем суточный ход с расстоянием
            // до записанного места цели. Якорь камеры может быть уже у планеты или станции.
            OrderKind::Follow => self.ships.get(&s.order.obj).is_some_and(|t| {
                t.star == s.star
                    && s.speed > 0.0
                    && if t.player.is_some() {
                        crate::targets::in_space(t)
                    } else if crate::targets::in_space(t) {
                        self.closing_in(s, t, st.anchor.get(&p))
                    } else {
                        crate::path::dist2(me, (t.x, t.y)) >= s.speed * s.speed
                    }
            }),
            _ => self.next_path(sid),
        }
    }

    fn closing_in(&self, s: &Ship, t: &Ship, was: Option<&FilmAnchor>) -> bool {
        /// Доля суточного хода, на которую надо приблизиться за сутки, чтобы лететь дальше.
        const GAIN: f64 = 0.05;
        /// Запас к радиусу слежения: корабли у цели расступаются. От дистанции выстрела (0,85 дальности) — не за неё.
        const SLACK: f64 = 0.15;
        let Some(was) = was else {
            return false;
        };
        let left = crate::path::dist((s.x, s.y), (t.x, t.y));
        let before = crate::path::dist(was.start, was.at);
        left > self.follow_ring(s, t).0 * (1.0 + SLACK) && left < before - s.speed * GAIN
    }

    /// Путь корабля на следующие сутки не пуст.
    fn next_path(&self, sid: ShipId) -> bool {
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        let Some(star) = self.stars.get(&s.star) else {
            return false;
        };
        let steps = self.steps_of(s.star);
        let ctx = Ctx {
            star,
            steps,
            day: self.day,
            has_player: steps == STEPS_PLAYER_STAR,
        };
        self.plan_ship(sid, &ctx)
            .is_some_and(|p| !p.nodes.is_empty() && !matches!(p.end, End::Clear))
    }

    pub fn day_ready(&self, ids: &[PlayerId]) -> bool {
        // Окно скрипта ждёт ответа — ход стоит (`crate::modal`).
        if self.modal_waiting() {
            return false;
        }
        let ps: Vec<&Player> = ids.iter().filter_map(|id| self.players.get(id)).collect();
        // Погибший, ждущий капсулу, сутки не держит, но и не ведёт.
        ps.iter().any(|p| p.dead.is_none()) && ps.iter().all(|p| self.player_ready(p))
    }
}
