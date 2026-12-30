use crate::ai::view::View;
use crate::model::*;

const ART_FUEL: u8 = 11;
const ART_NANO: u8 = 17;
/// Попыток выбора предмета нанороботом среди надетых и столько же среди остальных.
const NANO_TRIES: u32 = 30;

/// Предмет, который нанороботы умеют чинить, по виду.
fn nano_kind(k: u8) -> bool {
    matches!(k, 8 | 10..=22 | 26..=34 | 39..=41 | 43..=68 | 73)
}

/// Знание техники `s` на его месте: у станции и на планете рас и пиратов без «войны» — техуровень галактики. `None` —
/// не выросло.
pub(crate) fn learned_tech(v: &View, s: &Ship) -> Option<u8> {
    let level = crate::shopdata::tech_level(v.w).clamp(0, 8) as u8;
    if level <= s.gear.tech_knowledge {
        return None;
    }
    let at_station =
        || (s.docked).is_some_and(|d| v.w.ships.get(&d).is_some_and(|t| t.is_station()));
    let at_planet = || {
        s.planet
            .and_then(|p| v.w.planets.get(&p))
            .filter(|p| matches!(p.owner, 0..=4 | 7))
            .is_some_and(|p| {
                crate::ai::ranger::planet_relation_any(v, p, s) >= v.w.rules.balance.conduct.hostile
            })
    };
    (s.is_station() || at_station() || at_planet()).then_some(level)
}

impl World {
    /// Знание техники — при посадке и стыковке, у станций и игроков — и в начале суток. Игроку, у
    /// которого от этого предмет снаряжения стал годен или стал чиниться, — пузыри со списком.
    pub(crate) fn visit_tech(&mut self, id: ShipId) {
        let Some(s) = self.ships.get(&id) else {
            return;
        };
        // Вид мира строится, только если знание вообще может вырасти.
        if crate::shopdata::tech_level(self) <= i32::from(s.gear.tech_knowledge)
            || (s.docked.is_none() && s.planet.is_none() && !s.is_station())
        {
            return;
        }
        let Some(know) = learned_tech(&View::light(self), s) else {
            return;
        };
        let mut lists: [Vec<String>; 2] = Default::default();
        if self.is_player_ship(s) {
            let mut after = s.clone();
            after.gear.tech_knowledge = know;
            let repairs = |s: &Ship, it: &GearItem| {
                let know = i32::from(s.gear.tech_knowledge);
                self.repair_tech(it, know)
            };
            let items = s
                .gear
                .equipment
                .iter()
                .filter(|i| i.kind != crate::speed::HULL);
            for it in items {
                if !self.usable_by_tech(s, it) && self.usable_by_tech(&after, it) {
                    lists[0].push(self.item_name(it));
                }
                if !repairs(s, it) && repairs(&after, it) {
                    lists[1].push(self.item_name(it));
                }
            }
        }
        if let Some(s) = self.ships.get_mut(&id) {
            s.gear.tech_knowledge = know;
        }
        for (key, names) in ["NowCanUse", "NowCanRepair"].into_iter().zip(lists) {
            if names.is_empty() {
                continue;
            }
            let mut text = self.lines(&format!("Items.Equpments.{key}"));
            for n in names {
                text.push_str("<br>- ");
                text.push_str(&n);
            }
            self.upsert_message(id, key, 2, self.day as i32, text);
        }
    }

    /// Топливо (11) и нанороботы (17) корабля за сутки — после прибавки выхода двигателя.
    pub(crate) fn artefacts_day(&mut self, id: ShipId) {
        let Some(s) = self.ships.get(&id).filter(|s| !s.gear.artifacts.is_empty()) else {
            return;
        };
        let (fuel, nano) = (
            self.active_artifacts(s, ART_FUEL),
            self.active_artifacts(s, ART_NANO),
        );
        if fuel > 0
            && let Some(at) =
                (s.gear.equipment.iter()).position(|i| i.kind == crate::speed::TANK && i.installed)
        {
            let one = self.art_value(
                self.amplifies(&s.gear.equipment[at], ART_FUEL),
                ("kArtefactFuel", 2.0),
                ("kArtefactFuelEx", 2.0),
            );
            let add = (one * fuel as f64).round_ties_even() as u32;
            if let Some(s) = self.ships.get_mut(&id) {
                let t = &mut s.gear.equipment[at];
                t.fuel = t.fuel.max((t.fuel + add).min(u32::from(t.cap)));
            }
        }
        for _ in 0..nano {
            self.nano_repair(id);
        }
        if nano > 0 {
            self.refresh_ship_measures(id);
        }
    }

    /// Предмет, который чинит наноробот: до 30 попыток среди надетых, потом среди остальных, без тяг генератора.
    fn nano_pick(&self, s: &Ship) -> Option<usize> {
        let cfg = &self.rules.balance;
        let know = i32::from(s.gear.tech_knowledge);
        let fits = |it: &GearItem| {
            nano_kind(it.kind)
                && it.condition <= cfg.stores.nano_limit
                && !self.node_weapon(it)
                && self.repair_tech(it, know)
        };
        let seed = (self.ai.seed as u32).wrapping_add(self.day);
        [true, false].into_iter().find_map(|worn| {
            let list: Vec<usize> = (0..s.gear.equipment.len())
                .filter(|&i| s.gear.equipment[i].installed == worn)
                .collect();
            if list.is_empty() {
                return None;
            }
            (1..=NANO_TRIES)
                .map(|j| list[(seed.wrapping_add(j) % list.len() as u32) as usize])
                .find(|&i| fits(&s.gear.equipment[i]))
        })
    }

    fn nano_repair(&mut self, id: ShipId) {
        let Some((s, at)) = self
            .ships
            .get(&id)
            .and_then(|s| Some((s, self.nano_pick(s)?)))
        else {
            return;
        };
        let it = &s.gear.equipment[at];
        let owner = usize::from(it.owner).min(7);
        let one = self.rules.balance.stores.nano / crate::combat::DURABILITY[owner];
        let add = one * (1.0 + f64::from(u8::from(self.amplifies(it, ART_NANO))));
        let condition = (it.condition + add).min(100.0);
        let mended = it.broken && condition > 0.0;
        let name = self.item_name(it);
        let player = self.is_player_ship(s);
        if let Some(s) = self.ships.get_mut(&id) {
            let it = &mut s.gear.equipment[at];
            it.condition = condition;
            it.broken &= !mended;
        }
        if mended && player {
            let text = self
                .lines("Artefacts.ArtNano.RepairItem")
                .replace("<Name>", &crate::talk::yellow(&name));
            self.upsert_message(id, "", 2, self.day as i32, text);
        }
    }

    /// В галактике нет ни одного центра рейнджеров — сданные узлы игроков пропадают.
    pub(crate) fn nodes_day(&mut self) {
        let rich: Vec<(ShipId, i32)> = self
            .ships
            .values()
            .filter(|s| self.is_player_ship(s) && s.ai.base_nodes > 0)
            .map(|s| (s.id, s.ai.base_nodes))
            .collect();
        if rich.is_empty()
            || (self.ships.values()).any(|s| s.is_station() && self.station_kind(s.id) == "RC")
        {
            return;
        }
        let z = (self.ai.seed as u32).wrapping_mul(self.day / 10);
        for (id, nodes) in rich {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.base_nodes = 0;
            }
            self.ai.events.push(crate::aidata::GalaxyEvent {
                texts: Vec::new(),
                kind: "PlayerNodesNullified".into(),
                day: self.day as i32,
                data: vec![nodes],
            });
            let subs = [("Nod", nodes.to_string())];
            let text = self.news_text_z("GalaxyNews.RC.DeadBaseNod", z, &subs);
            self.upsert_message(id, "", 0, self.day as i32, text);
        }
    }
}
