//! Зарядка и заправка на экране корабля: слот 3 «зарядка / заправка» с предметом в
//! руке ([`crate::Command::Refill`]) и кнопки «зарядить все» `LoadRocketsInSlots` / `LoadRocketsInHold`
//! ([`crate::Command::LoadAll`]).
//!
//! - Топливо — бак (вид 43) и цистерна (вид 72): цена `n` единиц — формула заправки по владельцу
//!   места (у станции — 6, без `Ф`); отношение места не проверяется.
//! - Заряды — ракетное орудие (орудие с боезапасом): цена одного заряда `Ц₁ = Round(remap(T; 2 → 10, 7 → 100))`
//!   (`T` — техуровень галактики, с зажимом); на месте с отношением «плохо» (не главная пиратская) — отказ
//!   [`Reject::BadRelation`]. Орудие из руки после зарядки надевается в первое свободное место орудий.
//! - «Зарядить все»: сумма `Σ недостача · Ц₁` по неполным ракетным орудиям надетым (или в трюме), кроме предмета в
//!   руке; `0` — [`Reject::NotNeeded`]; денег мало — [`Reject::NoMoney`]; событие галактики `PlayerBuysMissiles`
//!   с суммой и числом зарядов.
//!
//! Где: склад или слот доступны — обитаемая планета с рынком или стыковка со станцией (`World::service_place`). На
//! экране корабля станции заряжается и заправляется станция, платит игрок.
//!
//! После «зарядить все» предмет в руке (`except`; из трюма, с места или со склада) надевается в первое свободное место
//! своего вида, артефакт — если второй такой не запрещён; места нет — остаётся,
//! где был.
//!
//! При заявке на бой аркады в мире заправка из трюма закрыта. Очередь и активный бой сервер проверяет перед командой.

use super::Place;
use crate::cmd::Reject;
use crate::model::*;
use crate::speed::{TANK, WEAPON_FIRST, WEAPON_LAST};

/// Цистерна.
pub const CISTERN: u8 = 72;
/// Событие галактики «зарядить все»: сумма и число зарядов.
const EVENT: &str = "PlayerBuysMissiles";

/// Что пополняет предмет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refill {
    Fuel,
    Ammo,
}

/// Что пополняет предмет `it` и сколько недостаёт: бак и цистерна — топливо, орудие с боезапасом
/// — заряды; прочее — `None`.
pub fn refill_of(it: &GearItem) -> Option<(Refill, u32)> {
    match it.kind {
        TANK | CISTERN => Some((Refill::Fuel, u32::from(it.cap).saturating_sub(it.fuel))),
        k if (WEAPON_FIRST..=WEAPON_LAST).contains(&k) => {
            let (left, max) = it.ammo?;
            Some((Refill::Ammo, max.saturating_sub(left)))
        }
        _ => None,
    }
}

impl World {
    /// Цена одного заряда `Ц₁ = Round(remap(T; 2 → 10, 7 → 100))` с зажимом 10…100.
    pub fn missile_unit(&self) -> i64 {
        let t = f64::from(crate::shopdata::tech_level(self));
        crate::speed::round_even(crate::speed::lerp_clamped(
            t,
            self.rules.balance.stores.low,
            self.rules.balance.stores.initial_cost,
            self.rules.balance.stores.high,
            self.rules.balance.stores.final_cost,
        )) as i64
    }

    /// Владелец места для цены топлива: планета — её владелец, станция — 6.
    fn fuel_owner(&self, at: Place) -> i32 {
        match at.kind {
            0 => self.planets.get(&at.id).map_or(6, |p| p.owner),
            _ => 6,
        }
    }

    /// Цена `n` единиц пополнения `what` для игрока корабля `payer` на его месте услуг; места нет — `None`.
    pub fn refill_price(&self, payer: ShipId, what: Refill, n: u32) -> Option<i64> {
        let at = self.service_place(payer).ok()?;
        Some(match what {
            Refill::Fuel => crate::ai::trade::fuel_price(self, n, self.fuel_owner(at)),
            Refill::Ammo => i64::from(n) * self.missile_unit(),
        })
    }

    /// Цена единицы пополнения для окна количества: топливо — без округления.
    pub fn refill_unit(&self, payer: ShipId, what: Refill) -> Option<f64> {
        let at = self.service_place(payer).ok()?;
        Some(match what {
            Refill::Fuel => crate::ai::trade::fuel_unit(self, self.fuel_owner(at)),
            Refill::Ammo => self.missile_unit() as f64,
        })
    }

    /// Слот 3: `n` единиц топлива или зарядов предмету `id` корабля `target` за деньги игрока
    /// корабля `payer`.
    pub(crate) fn refill(
        &mut self,
        payer: ShipId,
        target: ShipId,
        id: u32,
        n: u32,
    ) -> Result<(), Reject> {
        self.with_stored(payer, target, id, |w| w.refill_held(payer, target, id, n))
    }

    fn refill_held(
        &mut self,
        payer: ShipId,
        target: ShipId,
        id: u32,
        n: u32,
    ) -> Result<(), Reject> {
        self.service_place(payer)?;
        let t = self.ships.get(&target).ok_or(Reject::NoPlayer)?;
        let idx = t
            .gear
            .equipment
            .iter()
            .position(|i| i.id == id)
            .ok_or(Reject::NoItem)?;
        let item = &t.gear.equipment[idx];
        let (what, lack) = refill_of(item).ok_or(Reject::NoSlot)?;
        if what == Refill::Fuel && !item.installed && self.waits_for_arcade(payer) {
            return Err(Reject::InHyper);
        }
        if lack == 0 || n == 0 || n > lack {
            return Err(Reject::NotNeeded);
        }
        if what == Refill::Ammo {
            self.bad_relation(payer)?;
        }
        let price = self.refill_price(payer, what, n).ok_or(Reject::NotLanded)?;
        let money = self.ships.get(&payer).ok_or(Reject::NoPlayer)?.ai.money;
        if price > i64::from(money) {
            return Err(Reject::NoMoney);
        }
        if let Some(s) = self.ships.get_mut(&payer) {
            s.ai.money = (i64::from(s.ai.money) - price).max(0) as u32;
        }
        let Some(t) = self.ships.get_mut(&target) else {
            return Ok(());
        };
        let it = &mut t.gear.equipment[idx];
        match what {
            Refill::Fuel => it.fuel += n,
            Refill::Ammo => {
                if let Some(a) = it.ammo.as_mut() {
                    a.0 += n;
                }
            }
        }
        // Заряженное орудие из руки сразу встаёт в первое свободное место; мест нет — остаётся.
        if what == Refill::Ammo {
            self.wear_from_hand(target, id);
        }
        Ok(())
    }

    /// «Зарядить все»: ракетные орудия корабля `target` на местах (`hold` — в трюме), кроме
    /// `except` (предмет в руке), заряжаются полностью за деньги игрока корабля `payer`.
    pub(crate) fn load_all(
        &mut self,
        payer: ShipId,
        target: ShipId,
        hold: bool,
        except: Option<u32>,
    ) -> Result<(), Reject> {
        self.service_place(payer)?;
        self.bad_relation(payer)?;
        let unit = self.missile_unit();
        let t = self.ships.get(&target).ok_or(Reject::NoPlayer)?;
        let fill: Vec<(usize, u32)> = t
            .gear
            .equipment
            .iter()
            .enumerate()
            .filter(|(_, i)| i.installed != hold && Some(i.id) != except)
            .filter_map(|(k, i)| match refill_of(i) {
                Some((Refill::Ammo, lack)) if lack > 0 => Some((k, lack)),
                _ => None,
            })
            .collect();
        let sum: i64 = fill.iter().map(|(_, l)| i64::from(*l) * unit).sum();
        if sum <= 0 {
            return Err(Reject::NotNeeded);
        }
        let money = self.ships.get(&payer).ok_or(Reject::NoPlayer)?.ai.money;
        if sum > i64::from(money) {
            return Err(Reject::NoMoney);
        }
        if let Some(s) = self.ships.get_mut(&payer) {
            s.ai.money = (i64::from(s.ai.money) - sum).max(0) as u32;
        }
        let mut count = 0u32;
        if let Some(t) = self.ships.get_mut(&target) {
            for (k, lack) in &fill {
                if let Some(a) = t.gear.equipment[*k].ammo.as_mut() {
                    a.0 = a.1;
                    count += lack;
                }
            }
        }
        self.ai.events.push(crate::aidata::GalaxyEvent {
            texts: Vec::new(),
            kind: EVENT.into(),
            day: self.day as i32,
            data: vec![sum.min(i64::from(i32::MAX)) as i32, count as i32],
        });
        if let Some(id) = except {
            self.wear_after_all(payer, target, id);
        }
        Ok(())
    }
}
