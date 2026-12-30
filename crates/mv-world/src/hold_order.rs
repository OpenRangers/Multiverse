//! Порядок ячеек полосы трюма экрана корабля: выбор
//! игрока, который пишется в сейв. Держит его клиент и присылает серверу; мир хранит и перед записью сводит с кораблём.

use crate::model::*;
use crate::speed::HULL;

/// Ячейка: вид (0 пусто, 1 товар, 2 снаряжение, 3 артефакт), номер товара, номер предмета.
pub type HoldCell = (u8, u8, u32);

/// Свести прежний порядок `old` с кораблём: дыры остаются, кроме хвостовых; товар с
/// числом > 0 — на своей ячейке, новый — в начало; не надетые предметы (кроме корпуса), затем артефакты — на своих
/// ячейках, новые — в конец; прочие ячейки уходят.
pub fn hold_cells(old: &[HoldCell], s: &Ship) -> Vec<HoldCell> {
    let mut out: Vec<(HoldCell, bool)> = old.iter().map(|&c| (c, c.0 == 0)).collect();
    for (k, c) in s.ai.cargo.iter().enumerate() {
        if c.count == 0 {
            continue;
        }
        match out.iter_mut().find(|(x, _)| x.0 == 1 && x.1 == k as u8) {
            Some(x) => x.1 = true,
            None => out.insert(0, ((1, k as u8, 0), true)),
        }
    }
    let gear = (s.gear.equipment.iter())
        .filter(|g| g.kind != HULL)
        .map(|g| (2, g))
        .chain(s.gear.artifacts.iter().map(|g| (3, g)))
        .filter(|(_, g)| !g.installed);
    for (kind, g) in gear {
        match out.iter_mut().find(|(x, _)| x.0 >= 2 && x.2 == g.id) {
            Some(x) => *x = ((kind, 0, g.id), true),
            None => out.push(((kind, 0, g.id), true)),
        }
    }
    let mut out: Vec<HoldCell> = out.into_iter().filter(|x| x.1).map(|x| x.0).collect();
    while out.last().is_some_and(|c| c.0 == 0) {
        out.pop();
    }
    out
}

impl World {
    /// Порядок полосы трюма игрока `player` от его клиента. Ход не двигает.
    pub fn set_hold_order(&mut self, player: PlayerId, cells: &[HoldCell]) {
        if let Some(s) = self
            .players
            .get(&player)
            .map(|p| p.ship)
            .and_then(|id| self.ships.get_mut(&id))
        {
            s.ai.hold = hold_cells(cells, s);
        }
    }
}
