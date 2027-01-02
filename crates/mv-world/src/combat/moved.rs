//! Место и приказ корабля посреди суток звезды.
//!
//! Итог пути ложится на мир после боя ([`World::apply_plan`]), а в игре корабль садится, уходит, приходит и теряет приказ на
//! самом шаге движения. Коды скриптов посреди суток — `OnStep` 1…11, события боя — должны видеть корабль таким, какой он к этому шагу есть. На время кода мир
//! получает эти поля, сам бой их не замечает; что код в них поменял — правки, они ложатся поверх итога пути.
use super::*;
use crate::combat_events::{Op, Patch, Seg};

/// Что меняет в корабле его движение.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moved {
    planet: Option<PlanetId>,
    docked: Option<ShipId>,
    hyper: bool,
    afterburner: bool,
    order: Order,
    absolute: bool,
    kidnapped: bool,
}

/// Корабль звезды, которого в копиях боя нет (на планете, у причала, пришёл из гипера): поля движения и место до кода.
pub(crate) struct Aside {
    id: ShipId,
    was: Moved,
    home: (f64, f64),
    at: (f64, f64),
}

impl Moved {
    pub(crate) fn of(s: &Ship) -> Self {
        Self {
            planet: s.planet,
            docked: s.docked,
            hyper: s.hyper,
            afterburner: s.afterburner,
            order: s.order,
            absolute: s.ai.absolute,
            kidnapped: s.ai.kidnapped,
        }
    }

    /// Обменять поля с кораблём.
    pub(crate) fn swap(&mut self, s: &mut Ship) {
        let was = Self::of(s);
        (s.planet, s.docked, s.hyper) = (self.planet, self.docked, self.hyper);
        (s.afterburner, s.order) = (self.afterburner, self.order);
        (s.ai.absolute, s.ai.kidnapped) = (self.absolute, self.kidnapped);
        *self = was;
    }

    fn in_space(&self) -> bool {
        self.planet.is_none() && self.docked.is_none() && !self.hyper
    }

    /// Правки, которые делают из `self` поля `now`.
    fn patches(&self, now: &Self) -> Vec<Patch> {
        let mut out = Vec::new();
        let mut set = |changed: bool, path: &[&str], v: serde_json::Value| {
            if changed {
                let path = path.iter().map(|k| Seg::Key((*k).into())).collect();
                out.push((path, Op::Set(v)));
            }
        };
        set(
            self.planet != now.planet,
            &["planet"],
            serde_json::json!(now.planet),
        );
        set(
            self.docked != now.docked,
            &["docked"],
            serde_json::json!(now.docked),
        );
        set(self.hyper != now.hyper, &["hyper"], now.hyper.into());
        set(
            self.afterburner != now.afterburner,
            &["afterburner"],
            now.afterburner.into(),
        );
        set(
            self.kidnapped != now.kidnapped,
            &["ai", "kidnapped"],
            now.kidnapped.into(),
        );
        out.extend(order_patches(
            (self.order, self.absolute),
            (now.order, now.absolute),
        ));
        out
    }
}

/// Приказ, поставленный кодом посреди суток, ложится на корабль целиком: итог пути мог уже снять прежний, и правка одних
/// изменившихся полей дала бы смесь двух приказов.
pub(crate) fn order_patches(was: (Order, bool), now: (Order, bool)) -> Vec<Patch> {
    if was == now {
        return Vec::new();
    }
    let Ok(order) = serde_json::to_value(now.0) else {
        return Vec::new();
    };
    let absolute = vec![Seg::Key("ai".into()), Seg::Key("absolute".into())];
    vec![
        (vec![Seg::Key("order".into())], Op::Set(order)),
        (absolute, Op::Set(now.1.into())),
    ]
}

impl Fight<'_> {
    /// Кто к идущему шагу уже ушёл, сел, пришёл или долетел: их поля движения — в [`Fight::moved`].
    pub(crate) fn settle(&mut self) {
        let k = self.step.get();
        for (&id, p) in self.plans.iter() {
            if matches!(p.end, End::Move | End::TakeOff) || self.dead.contains_key(&id) {
                continue;
            }
            let Some(s) = (self.work.get(&id))
                .or_else(|| self.w.ships.get(&id))
                .filter(|s| s.star == self.star)
            else {
                continue;
            };
            let stop = p.stop.min(p.nodes.len()).max(1);
            let done = self.walked(id, k) >= stop;
            // Пришедший в эти же сутки летит к концу пути приказом «лететь» и теряет его там.
            let arriving = Order {
                kind: OrderKind::Fly,
                ..p.order
            };
            if let Some(m) = self.moved.get_mut(&id) {
                if matches!(p.end, End::JumpArrive | End::HoleExit) && done && m.order == arriving {
                    m.order = p.order;
                }
                continue;
            }
            let mut m = Moved::of(s);
            m.order = p.order;
            match p.end {
                End::Move | End::TakeOff => continue,
                End::Arrived if done => m.absolute = p.absolute.unwrap_or(m.absolute),
                // Втягивание предмета посадку и стыковку отменяет.
                End::Land(_) | End::Dock(_)
                    if !done || self.hooks.out.idle_at.contains_key(&id) =>
                {
                    continue;
                }
                End::Land(planet) => {
                    m.planet = Some(planet);
                    (m.absolute, m.kidnapped, m.afterburner) = (false, false, false);
                }
                End::Dock(host) => {
                    m.docked = Some(host);
                    (m.absolute, m.afterburner) = (false, false);
                }
                End::Depart { days, .. } if done => {
                    (m.planet, m.docked, m.hyper, m.afterburner) = (None, None, true, false);
                    m.order.state = days;
                }
                End::HoleEnter { side, .. } if done => {
                    (m.hyper, m.kidnapped, m.afterburner) = (true, false, false);
                    m.order.state = 2 | (side << 16);
                }
                End::Arrived | End::Depart { .. } | End::HoleEnter { .. } => continue,
                End::HoleExit | End::JumpArrive => {
                    (m.hyper, m.absolute) = (false, false);
                    if !done {
                        m.order = arriving;
                    }
                }
                End::HyperWait => {}
                // Уходит до первого шага, приходит при подготовке движения.
                End::TeleportOut { .. } => (m.hyper, m.afterburner) = (true, false),
                End::TeleportIn => (m.hyper, m.absolute) = (false, false),
                End::TeleportHere { half } if k >= half => {
                    (m.absolute, m.afterburner) = (false, false);
                }
                End::TeleportHere { .. } => continue,
                End::Clear => m.absolute = false,
            }
            self.moved.insert(id, m);
        }
    }

    /// Сошёл ли корабль к идущему шагу со сцены: сел, пристыкован, ушёл в гипер.
    pub(crate) fn off_space(&self, id: ShipId) -> bool {
        self.moved.get(&id).is_some_and(|m| !m.in_space())
    }

    /// Показать коду корабли с путём, которых в копиях боя нет.
    pub(crate) fn show_aside(&mut self) -> Vec<Aside> {
        let k = self.step.get();
        let ids: Vec<ShipId> = (self.plans.keys().copied())
            .filter(|id| !self.work.contains_key(id) && !self.dead.contains_key(id))
            .collect();
        let mut out = Vec::new();
        for id in ids {
            let arrived = self.moved.contains_key(&id).then(|| self.last_pos(id, k));
            let Some(s) = (self.w.ships.get_mut(&id)).filter(|s| s.star == self.star) else {
                continue;
            };
            let home = (s.x, s.y);
            if let Some(m) = self.moved.get_mut(&id) {
                m.swap(s);
                if m.hyper && !s.hyper {
                    (s.x, s.y) = arrived.unwrap_or(home);
                }
            }
            out.push(Aside {
                id,
                was: Moved::of(s),
                home,
                at: (s.x, s.y),
            });
        }
        out
    }

    /// Забрать их назад. Поля движения мир получит от пути, поэтому перемены кода в них — правками, как у копий боя.
    pub(crate) fn hide_aside(&mut self, list: Vec<Aside>) {
        for Aside { id, was, home, at } in list {
            let Some(s) = self.w.ships.get_mut(&id) else {
                self.moved.remove(&id);
                continue;
            };
            // `ShipConnect` построил новый путь: корабль уже в копиях боя, каким его оставил код.
            if self.work.contains_key(&id) {
                continue;
            }
            let mut patches = was.patches(&Moved::of(s));
            if (s.x, s.y) != at {
                for (key, v) in [("x", s.x), ("y", s.y)] {
                    patches.push((vec![Seg::Key(key.into())], Op::Set(v.into())));
                }
            }
            if let Some(m) = self.moved.get_mut(&id) {
                m.swap(s);
                (s.x, s.y) = home;
            }
            if !patches.is_empty() {
                match self.out.patches.iter_mut().find(|(ship, _)| *ship == id) {
                    Some((_, l)) => l.extend(patches),
                    None => self.out.patches.push((id, patches)),
                }
            }
        }
    }

    /// Код сменил кораблю приказ `was` на `order` до конца пути: посадки, стыковки и ухода по прежнему приказу уже не
    /// будет — корабль проходит путь и остаётся в космосе. В дыру входит только тот, у кого приказ «в дыру». Долетев, новый приказ «лететь» в другую точку он не теряет.
    pub(crate) fn order_changed(&mut self, id: ShipId, was: Order, order: Order) {
        let other = (was.kind, was.obj) != (order.kind, order.obj);
        let over = |p: &Plan| match p.end {
            End::Land(_) | End::Dock(_) | End::Depart { .. } | End::HoleEnter { .. } => other,
            End::Arrived => other || (was.x, was.y) != (order.x, order.y),
            _ => false,
        };
        if self.moved.contains_key(&id) || !self.plans.get(&id).is_some_and(over) {
            return;
        }
        let Some(p) = self.plans.to_mut().get_mut(&id) else {
            return;
        };
        p.burn_off |= matches!(p.end, End::Depart { .. });
        (p.end, p.order, p.absolute) = (End::Move, order, None);
        let p = p.clone();
        if let Some(x) = self.out.reconnected.get_mut(&id) {
            *x = p.clone();
        }
        self.out.halted.insert(id, p);
    }
}
