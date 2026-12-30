//! Поручиться за заключённых в правительстве планеты.
//!
//! - Заключённые — корабли звезды игрока на этой планете: рейнджер (не игрок) или пират со сроком тюрьмы > 0, не под
//!   скриптом (или под скриптом в состоянии «обычный ИИ»), по порядку кораблей звезды.
//! - Цена залога `З = max(100, Round(W / (141 − T)))`: `T` — оставшийся срок, `W` — богатство заключённого (поле корабля).
//! - Выкуп (при деньгах ≥ `З`): деньги −`З`, срок 0, отношение корабля к игроку +100 правилом корабля, приказ «взлёт» (у абсолютного приказа
//!   скрипта — без взлёта; при скорости ≤ 0 приказ снят, корабль остаётся на планете).
//! - Выкуп — поле статистики «выкупленные заключённые» +1 и `PRISONBAIL`.

use crate::ai::ranger::{Scripted, scripted};
use crate::ai::view::{LABEL_PIRATE, LABEL_RANGER, View};
use crate::cmd::Reject;
use crate::model::*;

/// Заключённый под залог: корабль и цена.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prisoner {
    pub ship: ShipId,
    pub price: i64,
}

impl World {
    /// Заключённые под залог на планете `pid` для игрока `sid`, по порядку кораблей звезды.
    pub fn prisoners(&self, sid: ShipId, pid: PlanetId) -> Vec<Prisoner> {
        let Some(me) = self.ships.get(&sid) else {
            return Vec::new();
        };
        let v = View::new(self);
        let mut list: Vec<&Ship> = self
            .ships
            .values()
            .filter(|s| {
                s.star == me.star
                    && s.planet == Some(pid)
                    && s.ai.prison > 0
                    && s.player.is_none()
                    && matches!(s.look.label, LABEL_RANGER | LABEL_PIRATE)
                    && scripted(&v, s) == Scripted::Free
            })
            .collect();
        list.sort_by_key(|s| s.list_pos);
        let mut out: Vec<Prisoner> = list
            .iter()
            .map(|s| Prisoner {
                ship: s.id,
                price: self.bail_price(
                    s.ai.prison.min(i32::MAX as u32) as i32,
                    i64::from(self.ship_measures(s).wealth),
                ),
            })
            .collect();
        // Севшие игроки этой планеты: срок — из их тюремного квеста, богатство — со складом и вкладом.
        for (&p, run) in &self.prison_runs {
            let Some(s) = self.ships.get(&run.ship) else {
                continue;
            };
            if s.id == sid || s.star != me.star || s.planet != Some(pid) || !s.ai.in_prison {
                continue;
            }
            let days = self.prison_sentence(p).unwrap_or(1);
            out.push(Prisoner {
                ship: s.id,
                price: self.bail_price(days, self.wealth(s)),
            });
        }
        out
    }

    /// Выкуп заключённого `ship`.
    pub(crate) fn gov_bail(
        &mut self,
        sid: ShipId,
        pid: PlanetId,
        ship: ShipId,
        price: i64,
    ) -> Result<(), Reject> {
        let p = self
            .prisoners(sid, pid)
            .into_iter()
            .find(|p| p.ship == ship)
            .ok_or(Reject::NotNeeded)?;
        if p.price != price {
            return Err(Reject::OfferChanged);
        }
        let me = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        if i64::from(me.ai.money) < p.price {
            return Err(Reject::NoMoney);
        }
        me.ai.money -= p.price as u32;
        // Севший игрок: квест снят, выход как после срока.
        if let Some(prisoner) = self
            .ships
            .get(&ship)
            .and_then(|s| s.player)
            .filter(|p| self.in_prison_quest(*p))
        {
            self.prison_bail_free(prisoner);
            self.ach_stat(sid, crate::achievements::Stat::PrisonBail, 1);
            return Ok(());
        }
        self.bump_relation(ship, sid, self.rules.balance.authority.freed);
        let Some(s) = self.ships.get_mut(&ship) else {
            return Err(Reject::NoPlayer);
        };
        s.ai.prison = 0;
        self.ach_stat(sid, crate::achievements::Stat::PrisonBail, 1);
        let Some(s) = self.ships.get_mut(&ship) else {
            return Err(Reject::NoPlayer);
        };
        if s.ai.script_absolute == 0 {
            // Скорость не положительна — приказ снимается, корабль остаётся на планете.
            s.order = if s.speed <= 0.0 {
                Order::none()
            } else {
                Order {
                    kind: OrderKind::TakeOff,
                    ..Order::default()
                }
            };
        }
        Ok(())
    }
}
