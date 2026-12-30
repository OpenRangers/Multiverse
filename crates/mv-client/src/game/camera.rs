use std::f32::consts::PI;

/// Радиус кругового смещения, единицы мира.
pub const WOBBLE: f32 = 30.0;
/// Запас от края экрана до корабля, при котором камера уже двигается, пиксели.
pub const MARGIN: f32 = 150.0;

/// Команда взлёта ставит слежение независимо от ViewFollowShip.
pub(super) fn takes_off(film: &mv_film::Film, player: u32) -> bool {
    use mv_film::EventKind::{TakeOff, Undock};
    film.events.iter().any(|event| {
        event.frame == 0
            && matches!(event.kind, TakeOff { ship, .. } | Undock { ship, .. } if ship == player)
    })
}

pub(super) fn view_command(film: &mv_film::Film, player: u32) -> Option<(f32, f32)> {
    use mv_film::EventKind::{HoleOut, JumpIn};
    let track = film.ships.iter().find(|t| t.id == player)?;
    let at_start = |f: fn(&mv_film::EventKind) -> Option<u32>| {
        film.events
            .iter()
            .any(|e| e.frame == 0 && f(&e.kind) == Some(player))
    };
    let hole = at_start(|k| match k {
        HoleOut { ship, .. } => Some(*ship),
        _ => None,
    });
    let jump = at_start(|k| match k {
        JumpIn { ship, .. } => Some(*ship),
        _ => None,
    });
    let step = if takes_off(film, player) || hole {
        track.from
    } else if jump {
        track.to
    } else {
        return None;
    };
    track.at(step).map(|p| (p.x.trunc(), p.y.trunc()))
}

/// Место корабля `id` в плёнке на шаге `frame`: севший по ходу суток — где исчез; весь
/// день на планете или станции (в плёнке его нет) и уже погибший — `None`.
pub(super) fn film_spot(film: &mv_film::Film, id: u32, frame: u16) -> Option<(f32, f32)> {
    let gone = film.events.iter().any(|e| {
        e.frame <= frame && matches!(e.kind, mv_film::EventKind::Destroyed { ship } if ship == id)
    });
    let track = film.ships.iter().find(|t| t.id == id).filter(|_| !gone)?;
    track
        .at(frame.clamp(track.from, track.to))
        .map(|p| (p.x.trunc(), p.y.trunc()))
}

/// Подвижная привязка команды 17. Номера относятся к одной плёнке.
#[derive(Clone, Copy, Debug)]
pub(super) enum MovingAnchor {
    Ship(u32),
    Planet(u32),
}

impl MovingAnchor {
    pub(super) fn at(self, film: &mv_film::Film, frame: u16) -> Option<(f32, f32)> {
        match self {
            Self::Ship(id) => {
                let ship = film.ships.iter().find(|s| s.id == id)?;
                let p = ship.at(frame.min(ship.to))?;
                Some((p.x, p.y))
            }
            Self::Planet(id) => film
                .planets
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.at(frame)),
        }
    }
}

/// За кем едет якорь (`DayResult::anchor_to`): цель посадки и следования — её место на каждом шаге. Цели в плёнке нет — якорь стоит в точке сервера.
pub(super) fn moving_anchor(film: &mv_film::Film, to: Option<(u8, u32)>) -> Option<MovingAnchor> {
    let (kind, id) = to?;
    let a = if kind == 0 {
        MovingAnchor::Planet(id)
    } else {
        MovingAnchor::Ship(id)
    };
    a.at(film, 0).is_some().then_some(a)
}

/// Центр вида в сутки прихода корабля `player`: после гипера — конец пути прихода, после дыры —
/// точка выхода; приход телепортом — место в конце суток; дробь отброшена. `None` — корабля в плёнке нет.
pub(super) fn arrival_view(film: &mv_film::Film, player: u32) -> Option<(f32, f32)> {
    view_command(film, player).or_else(|| {
        let track = film.ships.iter().find(|t| t.id == player)?;
        track.at(track.to).map(|p| (p.x.trunc(), p.y.trunc()))
    })
}

/// Окно просмотра личных событий камеры. При равном приоритете остаётся
/// первое событие, но пропустить надо всё окно, включая последующие совпадения.
#[derive(Default)]
struct Focus {
    cursor: usize,
    until: u16,
    target: Option<(f32, f32)>,
    locked: bool,
}

impl Focus {
    fn select(
        &mut self,
        events: &[mv_film::CameraEvent],
        ship: u32,
        step: u16,
        center: (f32, f32),
        half: (f32, f32),
        anchor: (f32, f32),
    ) -> (f32, f32) {
        if step >= self.until {
            let horizon = step + 30;
            self.until = horizon;
            self.locked = false;
            while let Some(e) = events.get(self.cursor).filter(|e| e.frame < horizon) {
                self.cursor += 1;
                if e.ship != ship || self.locked {
                    continue;
                }
                self.locked = true;
                self.until = e.frame + 30;
                let inside = |(x, y): (f32, f32)| {
                    x >= center.0 - half.0
                        && x < center.0 + half.0
                        && y >= center.1 - half.1
                        && y < center.1 + half.1
                };
                if !inside(e.start) || !inside(e.end) {
                    let dx = e.end.0 - e.start.0;
                    let dy = e.end.1 - e.start.1;
                    let length = dx.hypot(dy);
                    let scale = if length > 600. { 300. / length } else { 0.5 };
                    self.target = Some((e.start.0 + dx * scale, e.start.1 + dy * scale));
                }
            }
        }
        if !self.locked {
            self.target = Some(anchor);
        }
        // Если событие уже в первом окне и видно целиком, до него целью был центр карты.
        *self.target.get_or_insert(center)
    }
}

pub struct Camera {
    /// Центр, который видит экран.
    pub x: f32,
    pub y: f32,
    /// Положение камеры без кругового смещения.
    anchor: (f32, f32),
    /// Скорость прошлого шага.
    speed: f32,
    focus: Focus,
    /// Угол кругового смещения.
    phi: f32,
    /// Последнее применённое смещение. До первого шага оно нулевое, даже при φ = 0.
    offset: (f32, f32),
}

fn wobble(phi: f32) -> (f32, f32) {
    (phi.sin() * WOBBLE, -phi.cos() * WOBBLE)
}

impl Camera {
    pub fn new() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            anchor: (0.0, 0.0),
            speed: 1.0,
            focus: Focus::default(),
            phi: 0.0,
            offset: (0.0, 0.0),
        }
    }

    /// Поставить центр в точку (вход, прыжок, взлёт, кнопка «центр на корабле», прокрутка мышью).
    pub fn set(&mut self, x: f32, y: f32) {
        self.x = x;
        self.y = y;
        self.anchor = (x, y);
    }

    /// Начало движения за кораблём: положение — центр без кругового смещения, чтобы вид не прыгал.
    pub fn begin_follow(&mut self) {
        let (ox, oy) = self.offset;
        self.anchor = (self.x - ox, self.y - oy);
        self.focus = Focus::default();
    }

    pub(super) fn event_target(
        &mut self,
        events: &[mv_film::CameraEvent],
        ship: u32,
        step: u16,
        half: (f32, f32),
        anchor: (f32, f32),
    ) -> (f32, f32) {
        self.focus
            .select(events, ship, step, self.anchor, half, anchor)
    }

    /// Шаг плёнки к цели `target`: `true` — подошла ближе 2 точек.
    pub fn step_to(&mut self, target: (f32, f32)) -> bool {
        // В следующий шаг переходит округлённый видимый центр, без прежнего смещения.
        self.anchor = (self.x - self.offset.0, self.y - self.offset.1);
        self.advance(target)
    }

    fn advance(&mut self, target: (f32, f32)) -> bool {
        let (tx, ty) = (target.0 - self.anchor.0, target.1 - self.anchor.1);
        let dist = tx.hypot(ty);
        let arrived = dist < 2.0;
        if arrived {
            self.anchor = target;
        } else {
            let mut v = (dist * 0.1).max(1.0);
            v = v.clamp(self.speed * 0.9, self.speed * 1.1);
            v = v.min(dist);
            self.anchor.0 += tx / dist * v;
            self.anchor.1 += ty / dist * v;
            self.speed = v;
        }
        self.offset = wobble(self.phi);
        self.phi = (self.phi + PI / 256.0) % (2.0 * PI);
        self.x = (self.anchor.0 + self.offset.0).round_ties_even();
        self.y = (self.anchor.1 + self.offset.1).round_ties_even();
        arrived
    }

    /// Один шаг плёнки (их 200 за день). `p` — позиция корабля игрока (целая), `half` — полуразмеры полосы вокруг
    /// корабля: `экран/2 − 150` по каждой оси, в единицах мира.
    pub fn follow_step(&mut self, p: (f32, f32), half: (f32, f32)) {
        // У повтора своего якоря приказа нет. Сдвигаем базовую точку только на краю полосы.
        self.advance(film_target(p, self.anchor, half));
    }
}

/// Цель камеры на шаге плёнки: якорь `a`, если отрезок «место игрока `p` → якорь» не выходит из
/// прямоугольника `±half` вокруг `p`, иначе точка выхода; место игрока совпадает с якорем — оно само.
pub fn film_target(p: (f32, f32), a: (f32, f32), half: (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (a.0 - p.0, a.1 - p.1);
    let (hx, hy) = (half.0.max(0.0), half.1.max(0.0));
    if dx.abs() <= hx && dy.abs() <= hy {
        return a;
    }
    let k = (hx / dx.abs().max(1e-6)).min(hy / dy.abs().max(1e-6));
    (p.0 + dx * k, p.1 + dy * k)
}

/// Двигается ли камера в плёнке: якорь вне `±quarter` вокруг центра карты на старте плёнки
/// или «двигать обязательно».
pub fn film_moves(center: (f32, f32), anchor: (f32, f32), must: bool, quarter: (f32, f32)) -> bool {
    must || (anchor.0 - center.0).abs() > quarter.0 || (anchor.1 - center.1).abs() > quarter.1
}

/// Серия StarMapCenterView. Пропускаем уже отыгранные кольца. Все ожидающие
/// показывают один и тот же нулевой кадр в одной точке. Ограничиваем только его
/// повторную отрисовку, а не число колец, их сроки и порядок.
pub fn ring_frames_at(el: i64, count: i64, n: u32) -> impl Iterator<Item = u32> {
    let lifetime = i64::from(n.saturating_sub(1)) * 50;
    let first = if el < lifetime {
        0
    } else {
        (el - lifetime) / 200 + 1
    };
    let started = if el < 0 { 0 } else { (el / 200 + 1).min(count) };
    let end = (started + 255).min(count);
    (first..end).filter_map(move |k| ring_frame(el, 200 * k, n))
}

/// Кадр кольца `Bm.SI.2Ring`: нулевой кадр длится `delay` мс, остальные — по 50 мс, один проход; `None` —
/// кольцо отыграло (кадров `n`).
pub fn ring_frame(el: i64, delay: i64, n: u32) -> Option<u32> {
    let f = if el < delay {
        0
    } else {
        1 + ((el - delay) / 50) as u32
    };
    (el >= 0 && f < n).then_some(f)
}

/// Выбор доминатора для `X` / `Z`: расстояние — от корабля игрока `me`, кандидаты — в порядке списка
/// звезды. `X` (`far = false`) — ближайший: строго меньшее расстояние, при равенстве — первый. `Z` — самый дальний:
/// строго большее, начиная с 0, так что доминатор на расстоянии 0 не выбирается. Кандидатов нет — `None`.
pub fn pick_by_distance(
    me: (f32, f32),
    cands: &[(u32, f32, f32)],
    far: bool,
) -> Option<(u32, f32, f32)> {
    let mut best: Option<((u32, f32, f32), f32)> = None;
    for &c in cands {
        let d = (c.1 - me.0).hypot(c.2 - me.1);
        let take = match best {
            None => !far || d > 0.0,
            Some((_, b)) => (far && d > b) || (!far && d < b),
        };
        if take {
            best = Some((c, d));
        }
    }
    best.map(|(c, _)| c)
}
