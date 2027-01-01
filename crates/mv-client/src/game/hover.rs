//! Объект под мышью на экране системы: ищется при движении мыши и при движениях, которые игра повторяет
//! сама, а не каждый кадр; на плёнке суток найденная карточка стоит на месте.
use crate::screens::infoship;
use crate::screens::planet_ui::SpaceCard;
use mv_proto::StarId;

type Point = (f32, f32);

/// Что нашлось, в порядке поиска: ракета, корабль, предмет, станция (она — тоже [`Under::Ship`]), астероид, планета, звезда,
/// дыра.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Under {
    Missile(u32),
    Ship(u32),
    Item(u32),
    Rock(u32),
    Planet(u32),
    Star,
    Hole(u32),
}

/// Что лежит над картой в точке мыши.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cover {
    Open,
    /// Панель или полоса прокрутки: карточка прячется.
    Shut,
    /// Радар, напарники, сообщения: карта движение мыши пропускает, карточка остаётся.
    Pass,
}

/// Что видно мыши в этом кадре.
#[derive(Clone, Copy, Debug)]
pub(super) struct Eye {
    pub frame: u64,
    /// Плёнка суток или повтор, а не режим приказов.
    pub film: bool,
    /// Начало показа плёнки — какие сутки.
    pub from: i64,
    pub mouse: Point,
    /// Зажата правая кнопка.
    pub drag: bool,
    /// Зажата стрелка прокрутки.
    pub arrow: bool,
    pub cover: Cover,
    /// В полосе сообщений есть сообщения: на границе суток перелёта она перестраивается, и движение мыши повторяется.
    pub messages: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    Keep,
    Find,
    Hide,
}

/// Карточка корабля: данные с местом, графика и звезда, если корабль дальше радара.
pub(super) type ShipCard = (infoship::Shown, String, Option<StarId>);

/// Карточка плёнки: строки стоят, пока под мышью тот же объект тех же суток.
#[derive(Clone)]
pub(super) struct Seen {
    pub under: Under,
    pub from: i64,
    pub card: Option<ShipCard>,
    pub space: Option<SpaceCard>,
}

impl Seen {
    /// Прежние строки на новом месте `next`.
    fn moved(mut self, next: &Seen) -> Self {
        if let (Some((a, ..)), Some((b, ..))) = (&mut self.card, &next.card) {
            (a.1, a.2) = (b.1, b.2);
        }
        if let (Some(a), Some(b)) = (&mut self.space, next.space.clone()) {
            put(a, b);
        }
        self
    }

    pub(super) fn empty(&self) -> bool {
        self.card.is_none() && self.space.is_none()
    }
}

fn put(old: &mut SpaceCard, new: SpaceCard) {
    use SpaceCard::{Item, Planet, Star, Std};
    match (old, new) {
        (Star { at, .. }, Star { at: to, .. }) => *at = to,
        (
            Planet { at, size, .. },
            Planet {
                at: to, size: wh, ..
            },
        )
        | (
            Std { at, size, .. },
            Std {
                at: to, size: wh, ..
            },
        )
        | (
            Item { at, size, .. },
            Item {
                at: to, size: wh, ..
            },
        ) => (*at, *size) = (to, wh),
        _ => {}
    }
}

#[derive(Default)]
pub(super) struct Hover {
    seen: Option<Eye>,
    /// Где мышь была при последнем движении.
    at: Option<Point>,
    pub under: Option<Under>,
    /// Отпускание стрелки на плёнке спрятало карточку: этот объект её вернёт, только побывав не под мышью.
    mute: Option<Under>,
    /// Карточка плёнки.
    pub shown: Option<Seen>,
    /// Когда плёнка шла в последний раз, мс.
    film_ms: Option<u64>,
}

/// Столько после плёнки перелёт ещё ждёт своих следующих суток, не уходя с неё, мс.
const NEXT_DAY_MS: u64 = 1000;

impl Hover {
    /// Плёнка ли сейчас для мыши: `plays` — идёт; между сутками перелёта (`flies`), которые вот-вот продолжатся, — тоже.
    pub(super) fn filming(&mut self, plays: bool, flies: bool, now: u64) -> bool {
        if plays {
            self.film_ms = Some(now);
        }
        plays || flies && (self.film_ms).is_some_and(|t| now.saturating_sub(t) < NEXT_DAY_MS)
    }

    /// Карту не видно мыши: ничего не найдено, а потом поиск — сам.
    pub(super) fn block(&mut self) {
        *self = Self {
            film_ms: self.film_ms,
            ..Self::default()
        };
    }

    /// Следующий кадр ищет заново и без движения мыши.
    pub(super) fn again(&mut self) {
        self.at = None;
    }

    /// Найденное в точке мыши `p`; мышь с тех пор сдвинулась — `None`.
    pub(super) fn known(&self, p: Point) -> Option<Option<Under>> {
        (self.at == Some(p)).then_some(self.under)
    }

    /// Искать ли объект в этом кадре.
    pub(super) fn look(&mut self, e: Eye) -> Look {
        let old = self.seen.replace(e).filter(|o| o.frame + 1 >= e.frame);
        // Экран открылся, кончилась или началась плёнка.
        let entered = old.is_none_or(|o| o.film != e.film);
        let next_day = !entered && e.film && old.is_some_and(|o| o.from != e.from);
        let released = old.is_some_and(|o| o.arrow) && !e.arrow;
        let moved = self.at.replace(e.mouse) != Some(e.mouse);
        if entered || next_day {
            self.mute = None;
        }
        if entered {
            self.shown = None;
        }
        if e.drag {
            // С правой кнопкой: в приказах ищется всегда, на плёнке — никогда.
            return match (e.film, entered) {
                (false, _) => Look::Find,
                (true, true) => Look::Hide,
                (true, false) => Look::Keep,
            };
        }
        if e.film && released && !entered {
            self.mute = self.under.or(self.mute);
            return Look::Hide;
        }
        if e.arrow {
            return if entered || !e.film {
                Look::Hide
            } else {
                Look::Keep
            };
        }
        if !(moved || entered || released || next_day && e.messages) {
            return Look::Keep;
        }
        match e.cover {
            Cover::Open => Look::Find,
            Cover::Shut => {
                self.mute = None;
                Look::Hide
            }
            Cover::Pass if entered => Look::Hide,
            Cover::Pass => Look::Keep,
        }
    }

    pub(super) fn found(&mut self, under: Option<Under>) {
        if self.mute.is_some() && self.mute == under {
            self.under = None;
            return;
        }
        (self.mute, self.under) = (None, under);
    }

    /// Карточка плёнки над `next`: прежние строки того же объекта тех же суток — на новом месте.
    pub(super) fn show(&mut self, next: Seen) {
        let same = |s: &Seen| s.under == next.under && s.from == next.from && !s.empty();
        self.shown = Some(match self.shown.take().filter(same) {
            Some(old) => old.moved(&next),
            None => next,
        });
    }
}
