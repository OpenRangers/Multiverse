//! Строитель итога дня одного корабля: приказ «сейчас» по ходу ветвей дерева решений и что в итоге записать в мир.

use super::Act;
use super::queue::Goal;
use crate::model::*;

pub struct Tree {
    /// Приказ корабля сейчас (после действий уже пройденных ветвей).
    pub cur: Order,
    /// Текущий приказ «абсолютный».
    pub absolute: bool,
    /// Корабль без положительной скорости: ложится только следование.
    still: bool,
    orig: Order,
    set: Option<Goal>,
}

impl Tree {
    pub fn new(s: &Ship) -> Tree {
        Tree {
            cur: s.order,
            absolute: s.ai.absolute,
            still: s.speed <= 0.0,
            orig: s.order,
            set: None,
        }
    }

    /// Приказа нет.
    pub fn empty(&self) -> bool {
        self.cur.kind == OrderKind::None
    }

    pub fn kind(&self) -> OrderKind {
        self.cur.kind
    }

    /// Выдать приказ: он сбрасывает прежний и записывает признак «абсолютный», переданный ветвью. Без положительной скорости приказ, кроме следования, не ложится, а прежний снят.
    pub fn set(&mut self, g: Goal, absolute: bool) {
        if self.still && !matches!(g, Goal::Follow(..)) {
            return self.clear();
        }
        self.cur = g.order();
        self.absolute = absolute;
        self.set = Some(g);
    }

    /// Снять приказ.
    pub fn clear(&mut self) {
        self.cur = Order::none();
        self.absolute = false;
        self.set = None;
    }

    /// Итог для записи в мир.
    pub fn finish(&self) -> (Act, bool) {
        if let Some(g) = self.set {
            (Act::Set(g), self.absolute)
        } else if self.cur.kind == OrderKind::None && self.orig.kind != OrderKind::None {
            (Act::Clear, false)
        } else {
            (Act::Keep, false)
        }
    }
}
