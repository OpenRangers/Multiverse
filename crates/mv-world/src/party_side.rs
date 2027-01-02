//! Сторона одна на партию: в пиратский клан вступают и сторону меняют
//! все игроки сразу, платит один, звание и очки клана общие. Обе половины — настройки партии: сторона может
//! быть у каждого своя ([`World::private_clan_side`]), прогресс сюжета — тоже ([`World::private_clan_story`]).
//!
//! Вошедший в партию позже и партии до этого правила остаются как были: предложение пиратской базы видит всякий, кто не в
//! клане ([`crate::clan_story`]). Предыстория пирата (`EvoNewBeginnings`) — прошлое одного игрока, за собой она не ведёт.

use crate::ai::view::OWNER_PIRATES;
use crate::model::*;

impl World {
    /// Остальные игроки партии, если `sid` — корабль игрока.
    pub(crate) fn party_mates(&self, sid: ShipId) -> Vec<ShipId> {
        let ships = self.players.values().map(|p| p.ship);
        if !ships.clone().any(|id| id == sid) {
            return Vec::new();
        }
        ships
            .filter(|&id| id != sid && self.ships.contains_key(&id))
            .collect()
    }

    /// Игрок `sid` вступил в клан — вступают и остальные.
    pub(crate) fn party_joins_clan(&mut self, sid: ShipId) {
        if self.private_clan_side || self.start_background.is_some() {
            return;
        }
        let mut joined = Vec::new();
        for id in self.party_mates(sid) {
            let Some(s) = self.ships.get_mut(&id).filter(|s| !s.ai.true_clan) else {
                continue;
            };
            s.ai.true_clan = true;
            s.owner = OWNER_PIRATES;
            joined.push(id);
        }
        self.party_told(sid, &joined, "Вся партия теперь в пиратском клане");
    }

    /// Игрок `sid` сменил сторону — за ним и остальные, без платы: цена за всех одна.
    pub(crate) fn party_changes_side(&mut self, sid: ShipId, to_pirate: bool) {
        if self.private_clan_side {
            return;
        }
        let mut mates = self.party_mates(sid);
        mates.retain(|id| (self.ships[id].owner == OWNER_PIRATES) != to_pirate);
        for &id in &mates {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.true_clan |= to_pirate;
            }
            self.take_side(id, to_pirate, 0);
        }
        let what = if to_pirate {
            "Вся партия перешла на сторону пиратского клана"
        } else {
            "Вся партия вернулась на сторону Коалиции"
        };
        self.party_told(sid, &mates, what);
    }

    /// Остальным — сообщение, чьё это решение.
    fn party_told(&mut self, sid: ShipId, mates: &[ShipId], what: &str) {
        let name = self
            .ships
            .get(&sid)
            .map_or(String::new(), |s| s.name.clone());
        let text = format!("{what}. Так решил рейнджер {}.", crate::talk::yellow(&name));
        for &id in mates {
            self.upsert_message(id, "", 0, self.day as i32, text.clone());
        }
    }

    /// Звание и очки клана у пиратов партии — лучшие из них (по званию, потом по очкам): звания даёт сюжет клана, а он
    /// говорит с одним игроком. При индивидуальном прогрессе — у каждого свои.
    pub(crate) fn party_clan_progress(&mut self) {
        if self.private_clan_story {
            return;
        }
        let pirates: Vec<ShipId> = (self.players.values().map(|p| p.ship))
            .filter(|id| (self.ships.get(id)).is_some_and(|s| s.owner == OWNER_PIRATES))
            .collect();
        let of =
            |w: &World, id: ShipId| (w.ships[&id].ai.pirate_rank, w.ships[&id].ai.pirate_points);
        let Some(best) = pirates.iter().map(|&id| of(self, id)).max() else {
            return;
        };
        for id in pirates {
            if of(self, id) == best {
                continue;
            }
            if let Some(s) = self.ships.get_mut(&id) {
                (s.ai.pirate_rank, s.ai.pirate_points) = best;
            }
            if best.0 == crate::scripts::PIRATE_TOP {
                self.ach_once(id, "BARON");
            }
        }
    }
}
