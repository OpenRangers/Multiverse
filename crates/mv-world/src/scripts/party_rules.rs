//! Правила партии поверх модов: где задумка мода для одного игрока спорит с правилами партии. Код модов
//! не меняется — мир ведёт себя иначе только там, где названо здесь.
//!
//! - **Наёмники `ShuMercs` на охоте.** Состояние `MercHunting` каждые сутки ставит цели врага и погоню заново и ни
//!   мира, ни гибели цели не видит. Наёмник, взявший деньги за мир, бросает именно эту охоту; погибший игрок партии
//!   возвращается, и охоты за ним кончаются.
//! - **Шлюпка `ExpTC`.** Смертельный удар мод сам превращает в пересадку на корпус в 30 т, а прежний корабль бросает. В
//!   партии «без штрафа» корабль и так цел после гибели — шлюпка не срабатывает.

use super::events::{ON_ENTERING_FORM, ON_LEAVING_FORM, ON_RE_ENTERING_FORM};
use crate::death_rule::Penalty;
use crate::model::*;

const MERCS: &str = "Script.Mod_ShuMercs";
const LIFEBOAT: &str = "LifeboatLaunchInfo";

impl World {
    /// Наёмник `merc` (`None` — каждый) бросает охоту на игрока `target`: как сам мод, когда охота кончилась.
    pub(crate) fn end_hunt(&mut self, merc: Option<ShipId>, target: ShipId) {
        let Some(code) = self.script_code.get(MERCS) else {
            return;
        };
        let state = |name: &str| {
            let k = code.file.states.iter().position(|s| s.name == name)?;
            i32::try_from(k).ok()
        };
        let (Some(hunt), Some(calm)) = (state("MercHunting"), state("MercNormal")) else {
            return;
        };
        let Some(rec) = (self.ai.scripts.scripts.iter_mut()).find(|r| r.file == MERCS) else {
            return;
        };
        let mut done = Vec::new();
        for s in (rec.ships.iter_mut()).filter(|s| merc.is_none_or(|m| m == s.ship)) {
            if s.state == hunt && s.data[1] == target {
                (s.data[0], s.data[1], s.state) = (0, 0, calm);
                done.push(s.ship);
            }
        }
        for id in done {
            for b in (self.ai.script_ships.iter_mut()).filter(|b| b.ship == id && b.script == MERCS)
            {
                b.state = calm;
            }
            if let Some(s) = self.ships.get_mut(&id) {
                if s.ai.enemy == target {
                    s.ai.enemy = 0;
                }
                s.ai.script_absolute = 0;
                if s.order.kind == crate::OrderKind::Follow && s.order.obj == target {
                    s.order = Order::none();
                }
            }
        }
    }

    /// Молчат ли сведения `kind` корабля `ship` на событии `ev`: шлюпка игрока в партии «без штрафа».
    pub(crate) fn party_mutes(&self, ship: ShipId, kind: &str, ev: u8) -> bool {
        kind == LIFEBOAT
            && ![ON_ENTERING_FORM, ON_LEAVING_FORM, ON_RE_ENTERING_FORM].contains(&ev)
            && self.death_rule.penalty == Penalty::Respawn
            && self.players.len() + self.player_ships_free.len() > 1
            && self.players.values().any(|p| p.ship == ship)
    }
}
