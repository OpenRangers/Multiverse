use crate::ai::rng::ShipRng;
use crate::cmd::Reject;
use crate::model::*;
use crate::storage_page::SATELLITE;

/// Владелец «необитаемо».
pub const UNINHABITED: i32 = 6;
/// Артефакт «анализатор»: при работающем видны и неоткрытые находки.
pub const ART_ANALYZER: u8 = 20;
const ART_ARTEFACTOR: u8 = 38;

/// Средний размер артефактов видов 10…41, прочие — 0.
const ART_AVG_SIZE: [u8; 32] = [
    12, 4, 12, 7, 10, 8, 10, 3, 3, 12, 5, 10, 20, 3, 5, 50, 5, 8, 5, 10, 5, 6, 6, 7, 5, 3, 9, 7, 3,
    2, 15, 10,
];

/// Сетка находок: столбцов и строк.
pub const FIND_COLS: u8 = 14;
pub const FIND_ROWS: u8 = 7;

/// `Si[a, b](z) = a + z mod (b − a + 1)` — без тяги.
fn si(a: i32, b: i32, z: u32) -> i32 {
    if b < a {
        return a;
    }
    a + (z % (b - a + 1) as u32) as i32
}

/// Открыта ли находка: исследовано клеток её вида ≥ `k` и она доступна.
pub fn find_open(p: &Planet, f: &PlanetFind) -> bool {
    let k = usize::from(f.terrain.min(2));
    !f.blocked && p.surface[2 * k + 1] >= f.cell
}

pub fn order_finds(p: &mut Planet) {
    for i in 0..p.finds.len() {
        for j in i + 1..p.finds.len() {
            if p.finds[j].cell < p.finds[i].cell {
                p.finds.swap(i, j);
            }
        }
    }
    let mut busy = [[false; FIND_COLS as usize]; FIND_ROWS as usize];
    for f in &mut p.finds {
        f.col = f.col.min(FIND_COLS - 1);
        f.row = f.row.min(FIND_ROWS - 1);
        busy[usize::from(f.row)][usize::from(f.col)] = true;
    }
    for i in 0..p.finds.len() {
        let start = (p.finds[i].col, p.finds[i].row);
        for f in &mut p.finds[i + 1..] {
            if (f.col, f.row) != start {
                continue;
            }
            for row in &mut busy {
                row[0] = false;
            }
            busy[0][1] = false;
            let mut seen = [[false; FIND_COLS as usize]; FIND_ROWS as usize];
            let mut queue = std::collections::VecDeque::from([start]);
            seen[usize::from(start.1)][usize::from(start.0)] = true;
            let mut spot = None;
            while let Some((c, r)) = queue.pop_front() {
                // Своя клетка не выбирается, даже если её отметка снята.
                if (c, r) != start && !busy[usize::from(r)][usize::from(c)] {
                    spot = Some((c, r));
                    break;
                }
                for (dc, dr) in [(1i8, 0i8), (-1, 0), (0, 1), (0, -1)] {
                    let (nc, nr) = (c as i8 + dc, r as i8 + dr);
                    if (0..FIND_COLS as i8).contains(&nc) && (0..FIND_ROWS as i8).contains(&nr) {
                        let (nc, nr) = (nc as u8, nr as u8);
                        if !seen[usize::from(nr)][usize::from(nc)] {
                            seen[usize::from(nr)][usize::from(nc)] = true;
                            queue.push_back((nc, nr));
                        }
                    }
                }
            }
            let Some((c, r)) = spot else {
                continue;
            };
            busy[usize::from(r)][usize::from(c)] = true;
            f.col = c;
            f.row = r;
        }
    }
}

/// Вытесненный с орбиты зонд — в трюм корабля `s`: в конец списка снаряжения с местом `place`, занято другим
/// зондом — наименьшее свободное. Цель не снимается: на сутки она не влияет, но так зонд и пишется в сейв.
fn probe_ousted(s: &mut Ship, mut z: GearItem, place: i32) {
    let busy = |p: i32| {
        (s.gear.equipment.iter())
            .filter(|it| it.kind == SATELLITE)
            .filter_map(|it| it.satellite.as_ref())
            .any(|t| t.place == p)
    };
    let place = if busy(place) {
        (0..).find(|&p| !busy(p)).unwrap_or(place)
    } else {
        place
    };
    if let Some(t) = z.satellite.as_mut() {
        t.place = place;
    }
    s.gear.equipment.push(z);
}

impl World {
    /// Положить находку `item` на поверхность планеты `pid` и упорядочить находки. `false` — планеты нет или у
    /// неё нет клеток.
    pub fn put_find(&mut self, pid: PlanetId, item: GearItem) -> bool {
        let Some(p) = self.planets.get_mut(&pid) else {
            return false;
        };
        let cells = [p.surface[0], p.surface[2], p.surface[4]].map(|c| c.max(0));
        let total: i32 = cells.iter().sum();
        if total <= 0 {
            return false;
        }
        let done = |p: &Planet, k: usize| p.surface[2 * k + 1].max(0);
        let again = (0..3).all(|k| done(p, k) >= cells[k]);
        if again {
            for k in 0..3 {
                p.surface[2 * k + 1] = 0;
            }
        }
        let mut rng = ShipRng(p.ai.rng);
        let terrain = loop {
            let x = rng.int(1, total);
            let first = if x <= cells[0] {
                0
            } else if x <= cells[0] + cells[1] {
                1
            } else {
                2
            };
            // Исследованный вид уступает следующему по порядку, без новой тяги.
            if let Some(k) = (first..3).find(|&k| done(p, k) < cells[k]) {
                break k;
            }
        };
        let col = rng.int(0, i32::from(FIND_COLS) - 1) as u8;
        let row = rng.int(0, i32::from(FIND_ROWS) - 1) as u8;
        let cell = si(done(p, terrain) + 1, cells[terrain], rng.0);
        p.ai.rng = rng.0;
        p.finds.push(PlanetFind {
            col,
            row,
            terrain: terrain as u8,
            cell,
            blocked: false,
            item,
        });
        order_finds(p);
        if again {
            self.survey_reset(pid);
        }
        true
    }

    /// Необитаемая планета, на которой стоит игрок `sid`.
    pub fn wild_planet(&self, sid: ShipId) -> Result<PlanetId, Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if s.hyper {
            return Err(Reject::InHyper);
        }
        let pid = s.landed_on().ok_or(Reject::NotLanded)?;
        self.planets
            .get(&pid)
            .filter(|p| p.owner == UNINHABITED)
            .ok_or(Reject::NoPlanet)?;
        Ok(pid)
    }

    /// Зонд трюма `item` на орбиту `orbit`: в конец списка зондов игрока, цель — планета, место — орбита; зонд,
    /// стоявший на ней, — в трюм с прежним местом поставленного. Приватный чужой — отказ.
    pub(crate) fn probe_to_orbit(
        &mut self,
        sid: ShipId,
        item: u32,
        orbit: u8,
    ) -> Result<(), Reject> {
        let pid = self.wild_planet(sid)?;
        if orbit >= self.planets[&pid].orbits {
            return Err(Reject::NoSlot);
        }
        let there = self.probe_on(sid, pid, orbit);
        if let Some((owner, _)) = there {
            self.may_touch_probe(sid, owner, Reject::NoSlot)?;
        }
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let i = s
            .gear
            .equipment
            .iter()
            .position(|it| it.id == item && it.kind == SATELLITE && it.satellite.is_some())
            .ok_or(Reject::NoItem)?;
        let mut z = s.gear.equipment.remove(i);
        let slot = z.satellite.as_ref().map_or(0, |t| t.place);
        if let Some(t) = z.satellite.as_mut() {
            t.planet = pid;
            t.place = i32::from(orbit);
        }
        z.installed = false;
        let old = there.and_then(|(owner, j)| self.lift_probe(sid, owner, j));
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        if let Some(old) = old {
            probe_ousted(s, old, slot);
        }
        s.ai.satellites.push(z);
        self.refresh(sid);
        Ok(())
    }

    /// Снять зонд `j` из списка хозяина `owner` игроком `sid`; у чужого хозяина страницы склада со сводкой зондов — заново.
    fn lift_probe(&mut self, sid: ShipId, owner: ShipId, j: usize) -> Option<GearItem> {
        let sats = &mut self.ships.get_mut(&owner)?.ai.satellites;
        let z = (j < sats.len()).then(|| sats.remove(j))?;
        if owner != sid {
            self.rebuild_storage(owner);
        }
        Some(z)
    }

    /// Зонд с орбиты `from` на орбиту `to`: в конец списка зондов; `from = to` — возврат из руки на ту же орбиту.
    /// Стоявший на `to` — в руку, как взятый из трюма: в трюм игрока `sid` с местом `from`, на прежнюю орбиту поставленного
    /// он сам не вернётся. Переставленный общий зонд остаётся у хозяина, вытесненный — у вытеснившего.
    pub(crate) fn probe_swap(&mut self, sid: ShipId, from: u8, to: u8) -> Result<(), Reject> {
        let pid = self.wild_planet(sid)?;
        if to >= self.planets[&pid].orbits {
            return Err(Reject::NoSlot);
        }
        let (owner, a) = self.probe_on(sid, pid, from).ok_or(Reject::NoItem)?;
        self.may_touch_probe(sid, owner, Reject::NoItem)?;
        let there = (from != to).then(|| self.probe_on(sid, pid, to)).flatten();
        if let Some((o, _)) = there {
            self.may_touch_probe(sid, o, Reject::NoSlot)?;
        }
        let sats = &mut self
            .ships
            .get_mut(&owner)
            .ok_or(Reject::NoItem)?
            .ai
            .satellites;
        let mut z = sats.remove(a);
        if let Some(t) = z.satellite.as_mut() {
            t.place = i32::from(to);
        }
        sats.push(z);
        // У того же хозяина стоявший за взятым сдвинулся на одно место.
        let old = there.and_then(|(o, b)| {
            let b = b - usize::from(o == owner && b > a);
            self.lift_probe(sid, o, b)
        });
        if let (Some(old), Some(s)) = (old, self.ships.get_mut(&sid)) {
            probe_ousted(s, old, i32::from(from));
        }
        self.refresh(sid);
        Ok(())
    }

    /// Зонд трюма `item` уложен щелчком в ячейку полосы: в конец списка снаряжения, цель снята.
    pub(crate) fn probe_lay(&mut self, sid: ShipId, item: u32) -> Result<(), Reject> {
        self.wild_planet(sid)?;
        let list = &mut self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?.gear;
        let i = (list.equipment.iter())
            .position(|it| it.id == item && it.satellite.is_some())
            .ok_or(Reject::NoItem)?;
        let mut z = list.equipment.remove(i);
        if let Some(t) = z.satellite.as_mut() {
            t.planet = 0;
        }
        list.equipment.push(z);
        Ok(())
    }

    /// Номер зонда, который игрок видит на орбите `orbit` своей планеты.
    pub fn probe_at(&self, player: PlayerId, orbit: u8) -> Option<u32> {
        let sid = self.players.get(&player)?.ship;
        let (owner, j) = self.probe_on(sid, self.wild_planet(sid).ok()?, orbit)?;
        let probes = &self.ships.get(&owner)?.ai.satellites;
        probes.get(j).map(|z| z.id)
    }

    /// Зонд с орбиты `orbit` в трюм: место — после зондов трюма. Чужой — при общих зондах.
    pub(crate) fn probe_from_orbit(&mut self, sid: ShipId, orbit: u8) -> Result<(), Reject> {
        let pid = self.wild_planet(sid)?;
        let (owner, j) = self.probe_on(sid, pid, orbit).ok_or(Reject::NoItem)?;
        self.may_touch_probe(sid, owner, Reject::NoItem)?;
        let mut z = self.lift_probe(sid, owner, j).ok_or(Reject::NoItem)?;
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let next = s
            .gear
            .equipment
            .iter()
            .filter(|it| it.kind == SATELLITE)
            .filter_map(|it| it.satellite.as_ref())
            .map(|t| t.place + 1)
            .max()
            .unwrap_or(0);
        if let Some(t) = z.satellite.as_mut() {
            t.planet = 0;
            t.place = next;
        }
        s.gear.equipment.push(z);
        self.refresh(sid);
        Ok(())
    }

    /// Открытая находка клетки `col`, `row` — игроку: места в трюме меньше веса — отказ; товар — в трюм счётом
    /// (сумма стоимости прежняя: цена находки пропадает), артефакт — в артефакты, прочее — в трюм.
    pub(crate) fn take_find(&mut self, sid: ShipId, col: u8, row: u8) -> Result<(), Reject> {
        let pid = self.wild_planet(sid)?;
        let p = &self.planets[&pid];
        let seen = self
            .finds_for(sid, pid)
            .into_iter()
            .find(|x| {
                let f = &p.finds[x.index];
                x.open.is_some() && (f.col, f.row) == (col, row)
            })
            .ok_or(Reject::NoItem)?;
        let weight = p.finds[seen.index].item.size.max(0);
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if crate::ai::items::free_space(s) < weight {
            return Err(Reject::NoSpace);
        }
        let mut it = self.pick_find(pid, seen).ok_or(Reject::NoItem)?;
        let s = self.ships.get_mut(&sid).expect("корабль есть");
        it.installed = false;
        it.target = (0, 0);
        match it.kind {
            0..=7 => {
                let n = it.size.max(0) as u32;
                let c = &mut s.ai.cargo[usize::from(it.kind)];
                c.count = c.count.saturating_add(n);
                s.gear.cargo = s.gear.cargo.saturating_add(n);
            }
            8..=41 => {
                s.gear.artifacts.push(it.clone());
                // Хозяин дрона внутри транклюкатора — взявший игрок.
                self.packed_master(&it, sid);
            }
            _ => s.gear.equipment.push(it),
        }
        self.refresh(sid);
        Ok(())
    }

    /// Анализатор из слота, либо неустановленный при работающем артефакторе.
    /// При расчёте суток нужны два работающих артефактора ([`World::two_artefactors`]).
    pub fn analyzer_active(&self, s: &Ship, during_day: bool) -> bool {
        let need = usize::from(during_day || self.two_artefactors);
        let allow_uninstalled = self.active_artifacts(s, ART_ARTEFACTOR) > need;
        s.gear.artifacts.iter().any(|a| {
            self.art_acts(a, ART_ANALYZER) && !a.broken && (a.installed || allow_uninstalled)
        })
    }

    /// Оценка клада необитаемой планеты: 0 — клада нет, 4 — от 15 очков, 3 — от 5, 2 — от 1, иначе 1.
    pub fn treasure_grade(&self, pid: PlanetId, sid: ShipId) -> Option<u8> {
        let p = self.planets.get(&pid)?;
        let s = self.ships.get(&sid)?;
        if p.owner != crate::econ::OWNER_EMPTY || !self.analyzer_active(s, false) {
            return None;
        }
        let left = self.treasures_for(sid, pid);
        if left.is_empty() {
            return Some(0);
        }
        let sum: f64 = left.into_iter().map(|i| self.treasure_points(i)).sum();
        Some(match sum {
            x if x >= self.rules.balance.debris.rich => 4,
            x if x >= self.rules.balance.debris.good => 3,
            x if x >= self.rules.balance.debris.fair => 2,
            _ => 1,
        })
    }

    /// Очки предмета клада: товар — `число · средняя цена · 10⁻⁶`; орудие — `цена · средний размер / вес ·
    /// уровень · техуровень · 2,5·10⁻⁵`; прочее снаряжение — `цена · средний размер / вес · уровень² · 2,5·10⁻⁵`;
    /// микромодуль — `121 / (приоритет + 20)`; артефакт — `(средний размер · 0,5 / вес + 0,5) · 10`; хлам — 1; прочее —
    /// 0,001 (вес не меньше 1).
    fn treasure_points(&self, it: &GearItem) -> f64 {
        let wt = f64::from(it.size.max(1));
        let price = f64::from(it.price);
        let lv = f64::from(it.tech);
        let avg = |key: &str, d: f64| self.rules.shop.item_avg_size.get(key).copied().unwrap_or(d);
        match it.kind {
            0..=7 => {
                let mid = self.price_bounds()[usize::from(it.kind)].mid;
                f64::from(it.size.max(0)) * f64::from(mid) * 1e-6
            }
            8..=41 => {
                let a = it
                    .kind
                    .checked_sub(10)
                    .and_then(|i| ART_AVG_SIZE.get(usize::from(i)))
                    .map_or(0.0, |&a| f64::from(a));
                (a * self.rules.balance.debris.art_rate / wt + self.rules.balance.debris.art_base)
                    * self.rules.balance.debris.art_scale
            }
            42 => {
                price * self.rules.hull_average_size / wt
                    * lv
                    * lv
                    * self.rules.balance.debris.price
            }
            43..=49 => {
                let a = avg(
                    crate::ai::shop::GEAR_BLOCKS[usize::from(it.kind - 43)],
                    40.0,
                );
                price * a / wt * lv * lv * self.rules.balance.debris.price
            }
            50..=67 => {
                let k = it.kind - 49;
                let tech = f64::from(self.rules.balance.economy.weapon_level[usize::from(k - 1)]);
                price * avg(&format!("Weapon.{k}"), 30.0) / wt
                    * lv
                    * tech
                    * self.rules.balance.debris.price
            }
            crate::custom_weapons::KIND => self.custom_of(it).map_or(0.001, |c| {
                price * f64::from(c.avg_size) / wt
                    * lv
                    * f64::from(c.tech)
                    * self.rules.balance.debris.price
            }),
            crate::item_look::MODULE => {
                let pr = it
                    .mm
                    .as_ref()
                    .and_then(|r| self.rules.shop.module_by(r))
                    .map_or(100, |m| m.priority);
                self.rules.balance.debris.module
                    / f64::from(pr + self.rules.balance.debris.priority)
            }
            crate::item_look::USELESS => {
                let block = self.cfg_lang.block(&format!("UselessItems.{}", it.name));
                if ["CanBeABDrop", "CanBeTreasure", "CanBeReward"]
                    .iter()
                    .any(|flag| {
                        block
                            .and_then(|b| b.get(flag))
                            .is_some_and(|v| v.trim().parse::<i64>().is_ok_and(|n| n > 0))
                    })
                {
                    self.rules.balance.debris.special
                } else {
                    1.0
                }
            }
            _ => self.rules.balance.debris.fallback,
        }
    }

    /// Суток до конца по видам для игрока `sid` по рабочим зондам всех игроков на планете `pid`, при
    /// индивидуальном прогрессе — только своим: сумма скоростей вида (не больше остатка) > 0 —
    /// `min(999, ⌈остаток / скорость⌉)`, иначе 0.
    pub fn terrain_days(&self, sid: ShipId, pid: PlanetId) -> [i32; 3] {
        let Some(p) = self.planets.get(&pid) else {
            return [0; 3];
        };
        let done = self.explored(sid, pid);
        let mut sum = [0i32; 3];
        for s in (self.ships.values()).filter(|s| !self.private_survey || s.id == sid) {
            for z in s.ai.satellites.iter().filter(|z| !z.broken) {
                if let Some(t) = z.satellite.as_ref().filter(|t| t.planet == pid) {
                    for (k, v) in sum.iter_mut().enumerate() {
                        *v += i32::from(t.speed[k]);
                    }
                }
            }
        }
        std::array::from_fn(|k| {
            let left = (i64::from(p.surface[2 * k]) - i64::from(done[k])).max(0);
            let sp = i64::from(sum[k]).min(left);
            if sp > 0 {
                ((left + sp - 1) / sp).min(999) as i32
            } else {
                0
            }
        })
    }

    /// Сутки зондов на орбитах тягами ГПСЧ галактики `rng`; итог — открытые за сутки клетки по игрокам.
    pub(crate) fn probes_day(&mut self, rng: &mut ShipRng) -> Vec<(ShipId, i32)> {
        let ids: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        let mut out = Vec::new();
        for sid in ids {
            let Some(n) = self.ships.get(&sid).map(|s| s.ai.satellites.len()) else {
                continue;
            };
            let over = (n as i32 - self.probe_limit(sid)).max(0);
            let mut total = 0;
            for i in 0..n {
                let Some((planet, speed, per_day)) = self
                    .ships
                    .get(&sid)
                    .and_then(|s| s.ai.satellites.get(i))
                    .filter(|z| !z.broken)
                    .and_then(|z| z.satellite.as_ref())
                    .filter(|t| t.planet != 0)
                    .map(|t| (t.planet, t.speed, t.wear))
                else {
                    continue;
                };
                let opened = self.survey_step(sid, planet, speed);
                let mult = if opened > 0 {
                    1.0 + f64::from(over)
                } else {
                    self.rules.balance.debris.idle
                };
                let u = rng.unit();
                self.probe_wear(sid, i, u * f64::from(per_day) * mult);
                // Счётчик и профиль — после каждого спутника своим вызовом.
                if opened > 0 {
                    if let Some(s) = self.ships.get_mut(&sid) {
                        s.ai.achievements.cells = s.ai.achievements.cells.saturating_add(opened);
                    }
                    self.ach_add(sid, "ARCHEOLOGY", opened as u32);
                }
                total += opened;
            }
            if total > 0 {
                // Склад перестраивается ради сводки зондов, если зонд игрока что-то открыл.
                self.rebuild_storage(sid);
                out.push((sid, total));
            }
        }
        out
    }
}

/// Суток до конца для зонда со скоростями `speed`: наибольшее из видов, где его скорость > 0 и вид не готов;
/// 0 — делать нечего.
pub fn probe_days(days: [i32; 3], speed: [u8; 3]) -> i32 {
    (0..3)
        .filter(|&k| speed[k] > 0 && days[k] > 0)
        .map(|k| days[k])
        .max()
        .unwrap_or(0)
}
