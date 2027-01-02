use crate::ai::buy::{self, Shot};
use crate::combat_events::mark;
use crate::custom_weapons::{parse_shot, stock_flags};
use crate::speed::WEAPON_FIRST;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const STOCK: [(Shot, u32); 18] = [
    (Shot::Normal, mark::ENERGY),
    (Shot::Normal, mark::SPLINTER),
    (Shot::Normal, mark::ENERGY),
    (Shot::Rocket(3), mark::MISSILE),
    (Shot::Normal, mark::ENERGY | mark::DECELERATE | mark::DRAIN),
    (Shot::Chain(3), mark::ENERGY),
    (Shot::Normal, mark::SPLINTER),
    (Shot::Normal, mark::ENERGY | mark::DESTRUCT),
    (Shot::Splash, mark::SPLINTER),
    (Shot::Splash, mark::ENERGY),
    (Shot::Normal, mark::ENERGY),
    (Shot::Exploder, mark::ENERGY),
    (Shot::Area, mark::SPLINTER | mark::DESTRUCT),
    (Shot::Area, mark::ENERGY),
    (Shot::Torpedo, mark::MISSILE),
    (Shot::Normal, mark::SPLINTER | mark::ACID | mark::NO_DELTA),
    (Shot::Normal, mark::ENERGY | mark::SHOCK),
    (Shot::Rocket(5), mark::MISSILE | mark::MAGNETIC),
];

type Texts = BTreeMap<u8, [Option<String>; 2]>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Texts", into = "Texts")]
pub struct StockGuns([(Shot, u32); 18]);

impl Default for StockGuns {
    fn default() -> Self {
        Self(STOCK)
    }
}

impl From<Texts> for StockGuns {
    fn from(texts: Texts) -> Self {
        let mut guns = Self::default();
        for ((shot, marks), k) in guns.0.iter_mut().zip(1..) {
            let Some([kind, set]) = texts.get(&k) else {
                continue;
            };
            if let Some(text) = kind {
                let (name, n) = parse_shot(text);
                *shot = Shot::named(&name, n);
            }
            if let Some(text) = set {
                // Слепок сохраняет уже разобранную маску числом.
                *marks = text.parse().unwrap_or_else(|_| stock_flags(text));
            }
        }
        guns
    }
}

impl From<StockGuns> for Texts {
    fn from(guns: StockGuns) -> Self {
        let text = |(shot, marks): (Shot, u32)| {
            let (name, n) = shot.name();
            [Some(format!("{name}{n}")), Some(marks.to_string())]
        };
        (1..).zip(guns.0.map(text)).collect()
    }
}

impl StockGuns {
    pub(crate) fn is_stock(&self) -> bool {
        self.0 == STOCK
    }

    fn get(&self, kind: u8) -> Option<(Shot, u32)> {
        let k = kind.checked_sub(WEAPON_FIRST)?;
        self.0.get(usize::from(k)).copied()
    }

    /// Вид выстрела; не обычное орудие — `None`.
    pub(crate) fn shot(&self, kind: u8) -> Option<Shot> {
        Some(self.get(kind)?.0)
    }

    /// Метки попадания; не обычное орудие — 0.
    pub(crate) fn marks(&self, kind: u8) -> u32 {
        self.get(kind).map_or(0, |g| g.1)
    }

    /// Вид выстрела, класс урона и метки оценки ([`buy::gun_info`]).
    pub(crate) fn info(&self, kind: u8) -> Option<(Shot, u8, u8)> {
        self.get(kind)
            .map(|(shot, marks)| buy::gun_info(shot, marks))
    }
}
