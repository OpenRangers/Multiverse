//! Предметы узла. Бонусы боя обрабатываются отдельно.
//! Индекс предмета не меняется до конца боя, даже если предмет уже подобрали.
use crate::{
    battle::{Battle, Input},
    sphere::Pos,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hold {
    pub free: i32,
    pub hook: i32,
}

impl Hold {
    pub fn fits(self, mass: i32) -> bool {
        mass > 0 && self.free >= mass && self.hook >= mass
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pickup {
    pub pos: Pos,
    pub kind: u8,
    pub mass: i32,
    pub price: u32,
    pub taken: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub pickups: Vec<Pickup>,
    pub holds: Vec<Hold>,
    pub near: i32,
    pub reach: i32,
}

impl Field {
    pub(crate) fn hash_into(&self, eat: &mut impl FnMut(u64)) {
        if self.pickups.is_empty() {
            return;
        }
        eat(self.near as u64);
        eat(self.reach as u64);
        eat(self.holds.len() as u64);
        for h in &self.holds {
            eat(h.free as u64);
            eat(h.hook as u64);
        }
        eat(self.pickups.len() as u64);
        for x in &self.pickups {
            eat(x.pos.lon.to_bits());
            eat(x.pos.polar.to_bits());
            eat(u64::from(x.kind));
            eat(x.mass as u64);
            eat(u64::from(x.price));
            eat(x.taken.map_or(0, |id| id as u64 + 1));
        }
    }
}

impl Battle {
    fn collector(&self, slot: usize) -> Option<Pos> {
        let ship = if self.multi.is_some() {
            let pilot = self.pilots.get(slot)?;
            if pilot.quit {
                return None;
            }
            pilot.ship
        } else if slot == 0 {
            self.player
        } else {
            return None;
        };
        let o = self.obj(ship)?;
        (o.hp > 0 && !o.removed).then_some(o.pos)
    }

    /// Участник `slot` выбросил предмет на экране корабля: он ложится в `I(100, 150)` от корабля по курсу
    /// `I(0, 359)`; ближе 20 лежит другой — место выбирается снова, всего до 11 раз. Номер предмета — следующий.
    pub fn throw_out(&mut self, slot: usize, kind: u8, mass: i32, price: u32) {
        let from = self.collector(slot).unwrap_or(self.obs);
        let mut pos = from;
        for _ in 0..11 {
            let far = f64::from(self.sys.int(100, 150));
            let course = f64::from(self.sys.int(0, 359));
            pos = from.moved_along(course, far, self.r);
            let near = |x: &Pickup| x.taken.is_none() && self.dist(x.pos, pos) < 20.0;
            if !self.field.pickups.iter().any(near) {
                break;
            }
        }
        self.field.pickups.push(Pickup {
            pos,
            kind,
            mass,
            price,
            taken: None,
        });
    }

    /// Предмет под курсором уже выбран по проекции. Расстояние проверяем на шаре.
    pub fn can_take(&self, slot: usize, what: usize, alt: bool) -> bool {
        let Some(x) = self.field.pickups.get(what) else {
            return false;
        };
        if self.view != 0
            || x.taken.is_some()
            || !self.field.holds.get(slot).is_some_and(|h| h.fits(x.mass))
        {
            return false;
        }
        let Some(pos) = self.collector(slot) else {
            return false;
        };
        let d = self.dist(pos, x.pos);
        if alt {
            d < f64::from(self.field.near)
        } else {
            d <= f64::from(self.field.reach) && self.front_at(pos, x.pos)
        }
    }

    pub(crate) fn collect_inputs(&mut self, inputs: &[Input]) {
        if self.field.pickups.is_empty() {
            return;
        }
        // Порядок мест задан сервером. Израсходованный объём учитывается уже у следующей кучи.
        for (slot, input) in inputs.iter().enumerate().take(self.field.holds.len()) {
            if !input.take_near && input.take.is_none() {
                continue;
            }
            for i in 0..self.field.pickups.len() {
                if (input.take_near && self.can_take(slot, i, true))
                    || (input.take.map(usize::from) == Some(i) && self.can_take(slot, i, false))
                {
                    let x = &mut self.field.pickups[i];
                    x.taken = Some(slot);
                    self.field.holds[slot].free -= x.mass;
                }
            }
        }
    }
}
