//! События галактики о станциях, заданиях и торговле и утечка сломанного бака.

use crate::ai::rng::ShipRng;
use crate::model::*;
use crate::speed::TANK;

/// Класс предмета в событиях покупки и продажи.
fn item_class(kind: u8) -> &'static str {
    match kind {
        10..=41 => "Artefact",
        42 => "Hull",
        43 => "FuelTanks",
        44 => "Engine",
        45 => "Radar",
        46 => "Scaner",
        47 => "RepairRobot",
        48 => "CargoHook",
        49 => "DefGenerator",
        50..=68 => "Weapon",
        69 => "Protoplasm",
        71 => "MicroModule",
        72 => "Cistern",
        73 => "Satellite",
        74 => "TreasureMap",
        75 => "UselessCountableItem",
        _ => "UselessItem",
    }
}

/// Сколько топлива вытекает из сломанного бака по тяге `u`: 1…5.
pub(crate) fn leaked(cfg: &crate::balance::Attrition, u: f64) -> u32 {
    let steps = [cfg.leak_one, cfg.leak_two, cfg.leak_three, cfg.leak_four];
    1 + steps.iter().filter(|&&x| u >= x).count() as u32
}

impl World {
    /// Событие галактики сегодняшнего дня — в конец журнала.
    pub(crate) fn galaxy_event(&mut self, kind: &str, data: Vec<i32>, texts: Vec<String>) {
        self.ai.events.push(crate::aidata::GalaxyEvent {
            kind: kind.into(),
            day: self.day as i32,
            data,
            texts,
        });
    }

    /// Станция убрана из мира: погибла или снесена скриптом.
    pub(crate) fn ruins_destroyed_event(&mut self, s: &Ship) {
        self.galaxy_event(
            "RuinsDestroyed",
            vec![s.ship_type, s.id as i32, s.star as i32],
            vec![s.name.clone(), s.ai.type_key.clone()],
        );
    }

    /// Покупка (`buy`) или продажа предмета игроком: цена — с учётом состояния, место — вид (0 планета, 1 станция) и
    /// номер. При общей продаже из трюма или со склада место не записывается.
    pub(crate) fn trade_event(
        &mut self,
        buy: bool,
        it: &GearItem,
        price: i64,
        place: Option<(u8, u32)>,
    ) {
        let kind = if buy {
            "PlayerBuysEquipment"
        } else {
            "PlayerSellsEquipment"
        };
        let mut data = vec![
            i32::from(it.kind),
            i32::try_from(price).unwrap_or(i32::MAX),
            it.size,
            it.id as i32,
        ];
        if let Some((kind, id)) = place {
            data.extend([i32::from(kind), id as i32]);
        }
        let texts = vec![self.item_name(it), item_class(it.kind).into()];
        self.galaxy_event(kind, data, texts);
    }

    /// Течёт ли бак корабля: надет, сломан, артефакта топлива (11) нет.
    pub(crate) fn tank_leaks(&self, s: &Ship) -> bool {
        (s.gear.equipment.iter()).any(|i| i.kind == TANK && i.installed && i.broken)
            && self.active_artifacts(s, 11) == 0
    }

    /// Утечка бака игрока за сутки: пузырь — и при пустом баке; топлива на прыжок не хватило — приказ снят.
    pub(crate) fn player_leak(&mut self, id: ShipId) {
        let Some(s) = self.ships.get(&id).filter(|s| self.tank_leaks(s)) else {
            return;
        };
        let mut rng = ShipRng(s.ai.rng);
        let loss = leaked(&self.rules.balance.attrition, rng.unit());
        if let Some(s) = self.ships.get_mut(&id) {
            s.ai.rng = rng.0;
            for t in (s.gear.equipment.iter_mut()).filter(|i| i.kind == TANK && i.installed) {
                t.fuel = t.fuel.saturating_sub(loss);
            }
        }
        if let Some(text) = self.lines_opt("Items.FuelTanks.LostFuel") {
            self.trouble_message(id, text);
        }
        self.no_fuel_jump(id, None);
    }
}
