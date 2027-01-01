//! Новая игра в мире: первые корабли этапа 4 и станции этапа 5 — теми же порождениями, что
//! у суток (`birth.rs`, `ruins.rs`). Генератор (`mv-gen`) вызывает это на свежем мире сутки 0, до `OnStart` и
//! предпрогона.

use std::collections::BTreeMap;

use crate::ai::rng::ShipRng;
use crate::ai::view::{OWNER_DOMINATORS, OWNER_PIRATES, SIDE_COALITION};
use crate::birth::{Birth, CLAN_WARRIOR};
use crate::econ::{rd, remap};
use crate::model::*;

// Та же точность, что у контура в mv-gen::geom::seg_near.
fn adjacent(a: &[[f32; 4]], b: &[[f32; 4]]) -> bool {
    let near = |x: &[f32], y: &[f32]| (x[0] - y[0]).abs() < 0.1 && (x[1] - y[1]).abs() < 0.1;
    a.iter().any(|e| {
        b.iter().any(|f| {
            (near(&e[..2], &f[..2]) && near(&e[2..], &f[2..]))
                || (near(&e[..2], &f[2..]) && near(&e[2..], &f[..2]))
        })
    })
}

impl World {
    /// Ярусы этапа 2б: видимые в начале созвездия уже имеют ярус 0.
    /// Соседство задают общие рёбра контуров после скрытия созвездия 20.
    fn first_tiers(&self) -> BTreeMap<u32, usize> {
        self.spread_tiers(|s| s.visible)
    }

    /// Ярусы созвездий при загрузке: 0 — созвездие родной планеты игрока (в партии — игрока
    /// скриптов) и соседи по общему ребру нынешнего контура, поверх расчёта 3 — у созвездий, где боссы стоят сейчас.
    pub(crate) fn recount_sector_tiers(&mut self) {
        let home = crate::scripts::default_script_player(self)
            .and_then(|id| self.ships.get(&id))
            .and_then(|s| self.planets.get(&s.ai.home))
            .and_then(|p| self.stars.get(&p.star))
            .and_then(|st| {
                let id = st.ai.constellation;
                (self.ai.constellations.iter()).find(|c| c.id == id)
            });
        let tiers = self
            .spread_tiers(|s| home.is_some_and(|h| h.id == s.id || adjacent(&h.edges, &s.edges)));
        self.ai.sector_tiers = tiers;
    }

    /// Ярус удалённости созвездия `id`, 0…3.
    pub(crate) fn sector_tier(&self, id: u32) -> usize {
        self.ai.sector_tiers.get(&id).copied().unwrap_or(3)
    }

    /// Ярусы от созвездий яруса 0 (`near`) по общим рёбрам: два прохода, остальные — 3, у созвездий боссов — 3.
    fn spread_tiers(
        &self,
        near: impl Fn(&crate::aidata::Constellation) -> bool,
    ) -> BTreeMap<u32, usize> {
        let sectors = &self.ai.constellations;
        let mut tiers: BTreeMap<_, _> = sectors
            .iter()
            .map(|s| (s.id, if near(s) { 0 } else { 3 }))
            .collect();
        for step in 0..2 {
            for s in sectors {
                if tiers[&s.id] == 3
                    && sectors
                        .iter()
                        .any(|other| tiers[&other.id] == step && adjacent(&s.edges, &other.edges))
                {
                    tiers.insert(s.id, step + 1);
                }
            }
        }
        for boss in self.ai.bosses.iter().filter_map(|id| self.ships.get(id)) {
            if let Some(z) = self.stars.get(&boss.star) {
                tiers.insert(z.ai.constellation, 3);
            }
        }
        tiers
    }

    fn needs_first_dominator(&self, star: StarId, threshold: f64) -> bool {
        let doms = self.ships.values().filter(|s| {
            s.star == star && !s.hyper && s.look.label == crate::ai::view::LABEL_DOMINATOR
        });
        let count = doms.clone().count();
        if count >= self.rules.balance.founding.maximum {
            return false;
        }
        if count < self.rules.balance.founding.minimum {
            return true;
        }
        let v = crate::ai::view::View::light(self);
        doms.filter(|s| !self.ai.bosses.contains(&s.id))
            .map(|s| crate::ai::progress::strength_share(&v, s))
            .sum::<f64>()
            < threshold
    }

    /// Этап 4: планеты по общему списку, корабли по владельцу — коалиция: два транспорта, воин и рейнджер, пока
    /// рейнджеров (с игроком) меньше `1,2 ×` коалиционных звёзд; доминаторы — по весам вида, пока их в звезде мало;
    /// пираты — два пирата и три «воина» пиратской планеты. Генератор каждой планеты — её собственный. Возвращает число
    /// новых кораблей.
    pub fn first_ships(&mut self) -> usize {
        let order: Vec<PlanetId> = if self.ai.planet_order.is_empty() {
            self.planets.keys().copied().collect()
        } else {
            self.ai.planet_order.clone()
        };
        let coalition = self
            .stars
            .values()
            .filter(|s| s.ai.control[0] == SIDE_COALITION)
            .count() as f64;
        let tiers = self.first_tiers();
        self.ai.sector_tiers.clone_from(&tiers);
        let before = self.ships.len();
        for id in order {
            let Some(p) = self.planets.get(&id).cloned() else {
                continue;
            };
            let mut rng = ShipRng(p.ai.rng);
            match p.owner {
                0..=4 => {
                    self.birth(&p, &mut rng, Birth::Trader);
                    self.birth(&p, &mut rng, Birth::Trader);
                    self.birth(&p, &mut rng, Birth::Warrior { flagship: false });
                    // Игрок уже в списке рейнджеров: его заводят до этапа 4 ([`World::new_player`]).
                    if (self.ai.ranger_ids.len() as f64)
                        < self.rules.balance.founding.rangers * coalition
                    {
                        self.birth(&p, &mut rng, Birth::Ranger);
                        // После каждого рейнджера этапа 4 — только сила.
                        self.recount_strength();
                    }
                }
                OWNER_DOMINATORS => {
                    let series = self
                        .stars
                        .get(&p.star)
                        .map_or(0, |s| s.ai.control[2].min(2));
                    let (_, _, dom) = self.star_sides();
                    let level = rd(remap(
                        dom as f64,
                        0.0,
                        100.0,
                        self.rules.balance.scenarios.dom_level,
                        1.0,
                    ));
                    let tier = self
                        .stars
                        .get(&p.star)
                        .and_then(|s| tiers.get(&s.ai.constellation))
                        .copied()
                        .unwrap_or(3);
                    let threshold = self.rules.balance.spawn.start[tier];
                    for _ in 0..self.rules.balance.founding.maximum {
                        if !self.needs_first_dominator(p.star, threshold) {
                            break;
                        }
                        let no_bertor = self.bertor_in_constellation(p.star, series);
                        let kind = self
                            .rules
                            .balance
                            .spawn
                            .draw_kind(level, no_bertor, &mut rng);
                        self.birth(&p, &mut rng, Birth::Dominator { kind, series });
                    }
                }
                OWNER_PIRATES => {
                    for kind in [0, 0, CLAN_WARRIOR, CLAN_WARRIOR, CLAN_WARRIOR] {
                        let b = Birth::Pirate {
                            clan: true,
                            kind,
                            percent: 100,
                        };
                        self.birth(&p, &mut rng, b);
                    }
                }
                _ => {}
            }
            if let Some(q) = self.planets.get_mut(&id) {
                q.ai.rng = rng.0;
            }
        }
        self.ships.len() - before
    }

    /// Этап 5: шесть станций — центр рейнджеров, научная база, медицинский центр в звезде игрока `player`;
    /// пиратская база в 3-й ближайшей, бизнес-центр в 1-й, военная база во 2-й (`nearest` — 1…3-я ближайшие по таблице
    /// расстояний звезды игрока). В конце — пересчёт кораблей звёзд по видам.
    pub fn first_stations(&mut self, player: StarId, nearest: [StarId; 3]) -> Vec<ShipId> {
        let mut out = Vec::new();
        for (kind, star) in [
            (6, player),
            (9, player),
            (11, player),
            (7, nearest[2]),
            (10, nearest[0]),
            (8, nearest[1]),
        ] {
            if self.stars.contains_key(&star) {
                out.push(self.place_station(kind, star, player));
            }
        }
        self.recount_ship_types();
        out
    }
}
