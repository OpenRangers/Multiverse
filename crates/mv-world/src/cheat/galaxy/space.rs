use super::{Ctx, Did};
use crate::ai::galaxy::HOLE_GRAPH;
use crate::econ::OWNER_EMPTY;
use crate::model::*;
use crate::speed::{ENGINE, TANK};
use crate::targets::in_space;
use mv_core::cheat::Place;

/// Бомба (вид предмета).
const BOMB: u8 = 24;
/// `TENBOMB`: число и расстояния от игрока; «взведена» — признак уничтожения 2 (сейв игры после кода).
const BOMBS: usize = 10;
const ARMED: i32 = 2;
const BOMB_RANGE: (i32, i32) = (300, 700);
/// `RANGERSDREAM`: узлов всего и расстояния от игрока.
const NODES: i32 = 10_000;
const NODE_RANGE: (i32, i32) = (50, 250);
/// Стопка узлов `RANGERSDREAM`; осталось меньше верхней — весь остаток одной.
const NODE_STACK: (i32, i32) = (10, 100);
/// `HOLE`: дальше безопасного радиуса звезды и дальше игрока; второй конец — от центра.
const HOLE_SAFE: f64 = 100.0;
const HOLE_FAR: f64 = 200.0;
const HOLE_END: (i32, i32) = (1000, 2000);
/// Карта босса: в списке арен `Data.ABMap` её нет.
const MAP_BOSS: &str = "ABMap.map_boss";

impl World {
    /// Случайная точка на расстоянии `lo…hi` от `(x, y)`.
    fn spot_near(&mut self, (x, y): (f64, f64), (lo, hi): (i32, i32)) -> (f64, f64) {
        let a = f64::from(self.sys_ri(0, 359)).to_radians();
        let r = f64::from(self.sys_ri(lo, hi));
        (x + a.sin() * r, y - a.cos() * r)
    }

    /// Предмет — в космос звезды в точку.
    fn lay_in_space(&mut self, star: StarId, (x, y): (f64, f64), item: GearItem) {
        let count = if crate::countables::is_stack(item.kind) {
            item.stack_n()
        } else {
            1
        };
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        st.ai.items.push(crate::aidata::AiItem {
            id: item.id,
            kind: item.kind,
            x,
            y,
            size: item.size,
            price: item.price,
            count,
        });
        st.items.push(crate::look::SpaceItem {
            id: item.id,
            kind: item.kind,
            x,
            y,
            size: item.size,
            owner: item.owner,
            count,
            flag: item.space_flag(),
            dom_series: item.dom_series,
            config_name: item.name.clone(),
            ..Default::default()
        });
        self.ai.space_gear.insert(item.id, item);
    }

    pub(super) fn ten_bombs(&mut self, c: Ctx) -> Did {
        if !self.cheat_space(c) {
            return Did::Miss;
        }
        let s = &self.ships[&c.sid];
        let (star, at) = (s.star, (s.x, s.y));
        let owner = (self.planets.get(&s.ai.home)).map_or(s.race as u8, |p| p.owner as u8);
        for _ in 0..BOMBS {
            let p = self.spot_near(at, BOMB_RANGE);
            let mut bomb = self.artifact(BOMB, owner, Some(c.sid));
            bomb.destroy = ARMED;
            self.lay_in_space(star, p, bomb);
        }
        Did::Done
    }

    /// `RANGERSDREAM`: россыпи узлов случайных серий вокруг игрока: точка квадрата, пока не попадёт в кольцо.
    pub(super) fn rangers_dream(&mut self, c: Ctx) -> Did {
        if !self.cheat_space(c) {
            return Did::Miss;
        }
        let s = &self.ships[&c.sid];
        let (star, at) = (s.star, (s.x, s.y));
        let mut left = NODES;
        while left > 0 {
            let n = if left < NODE_STACK.1 {
                left
            } else {
                self.sys_ri(NODE_STACK.0, NODE_STACK.1)
            };
            let series = self.sys_ri(0, 2) as u8;
            let (dx, dy) = loop {
                let d = (NODE_RANGE.0, NODE_RANGE.1);
                let (dx, dy) = (self.sys_ri(-d.1, d.1), self.sys_ri(-d.1, d.1));
                if (d.0 * d.0..=d.1 * d.1).contains(&(dx * dx + dy * dy)) {
                    break (f64::from(dx), f64::from(dy));
                }
            };
            let p = (at.0 + dx, at.1 + dy);
            let nodes = self.new_nodes(n, series, true);
            self.lay_in_space(star, p, nodes);
            left -= n;
        }
        Did::Done
    }

    /// `DROP`: ближайший к игроку корабль звезды в обычном космосе — не босс, не станция, не дрон и не корабль игрока
    /// партии — выбрасывает снаряжение, кроме корпуса, надетых двигателя и бака и предметов с запретом выброса; артефакты
    /// и товары остаются. Такого нет — код молчит.
    pub(super) fn drop_nearest(&mut self, c: Ctx) -> Did {
        if !self.cheat_space(c) {
            return Did::Miss;
        }
        let me = &self.ships[&c.sid];
        let dist = |s: &Ship| (s.x - me.x).powi(2) + (s.y - me.y).powi(2);
        let near = (self.ships.in_star(me.star))
            .filter(|s| in_space(s) && !s.is_station() && !self.is_player_ship(s))
            .filter(|s| s.ai.drone.is_none() && s.look.label != crate::drone::LABEL_TRANCLUCATOR)
            .filter(|s| !self.ai.bosses.contains(&s.id))
            .min_by(|a, b| dist(a).total_cmp(&dist(b)).then(a.id.cmp(&b.id)));
        let Some(s) = near else {
            return Did::Miss;
        };
        let id = s.id;
        let hull = crate::shipcmd::own_hull(&s.gear.equipment);
        let items = (s.gear.equipment.iter().rev())
            .filter(|i| Some(i.id) != hull && !(i.installed && matches!(i.kind, ENGINE | TANK)))
            .filter(|i| !i.no_drop && !s.ai.no_drop)
            .map(|i| i.id)
            .collect::<Vec<_>>();
        for item in items {
            self.throw_gear(id, item);
        }
        self.refresh_ship_measures(id);
        Did::Done
    }

    /// `BOOM` на экране системы: кораблям звезды — «уничтожить», гибнут они в ближайшие сутки обычным путём. Корабли игроков, ушедшие в гипер и стоящие на необитаемой планете не
    /// трогаются; станция, у которой стоит игрок партии (и та, у которой стоит она), тоже цела: с ней погиб бы и он. На прочих экранах ничего не происходит, но цена берётся.
    pub(super) fn boom(&mut self, c: Ctx) -> Did {
        let Some(star) = (self.ships.get(&c.sid))
            .filter(|s| c.call.place == Place::System && !s.hyper)
            .map(|s| s.star)
        else {
            return Did::Done;
        };
        let mut keep: Vec<ShipId> = (self.ships.in_star(star))
            .filter(|s| self.is_player_ship(s))
            .map(|s| s.id)
            .collect();
        let mut n = 0;
        while let Some(&id) = keep.get(n) {
            n += 1;
            let dock = self.ships.get(&id).and_then(|s| s.docked);
            keep.extend(dock.filter(|d| !keep.contains(d)));
        }
        let dead_planet =
            |p: PlanetId| (self.planets.get(&p)).is_some_and(|p| p.owner == OWNER_EMPTY);
        let list: Vec<ShipId> = (self.ships.in_star(star))
            .filter(|s| !s.hyper && !keep.contains(&s.id) && !s.planet.is_some_and(dead_planet))
            .map(|s| s.id)
            .collect();
        for id in list {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.to_destroy = true;
            }
        }
        Did::Done
    }

    fn arena_known(&self, key: &str) -> bool {
        if key == MAP_BOSS {
            return true;
        }
        if !key.starts_with("ABMap.") || key.ends_with('_') {
            return false;
        }
        self.resource_keys.contains(key)
            || match self.cfg_main.block("Data.ABMap") {
                Some(maps) => {
                    (maps.blocks()).any(|(_, b)| b.get("Path").is_some_and(|p| p.trim() == key))
                }
                None => (1..=15).any(|k| key == format!("ABMap.map_{k}")),
            }
    }

    /// `HOLE`: дыра на арену `c.call.text` — на луче от центра системы через игрока; второй конец в той же звезде.
    pub(super) fn cheat_hole(&mut self, c: Ctx) -> Did {
        if !self.cheat_space(c) || !self.arena_known(&c.call.text) {
            return Did::Miss;
        }
        let s = &self.ships[&c.sid];
        let (star, x, y) = (s.star, s.x, s.y);
        let r = x.hypot(y);
        // Игрок в самом центре — луч вверх.
        let (ux, uy) = if r > 0.0 { (x / r, y / r) } else { (0.0, -1.0) };
        let safe = self.stars.get(&star).map_or(0.0, |st| st.safe_radius);
        let far = (safe + HOLE_SAFE).max(r + HOLE_FAR);
        let (x2, y2) = self.spot_near((0.0, 0.0), HOLE_END);
        let id = self.take_hole_id();
        self.holes.insert(
            id,
            Hole {
                id,
                star1: star,
                x1: ux * far,
                y1: uy * far,
                star2: star,
                x2,
                y2,
                day: self.day as i32,
                kind: 1,
                graph: HOLE_GRAPH.into(),
                map: c.call.text.clone(),
            },
        );
        self.hole_made(id);
        Did::Done
    }
}
