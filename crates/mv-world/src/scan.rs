use crate::Reject;
use crate::ai::view::View;
use crate::combat::dom_series;
use crate::model::*;

/// Вид транклюкатора.
const LABEL_TRANCLUCATOR: u8 = 5;

impl Ship {
    /// Правая кнопка в ангаре: запрет цели действует и без проверки силы сканера.
    pub fn hangar_scan_allowed(&self) -> bool {
        self.look.dominator.is_none() && !self.ai.no_scan
    }
}

impl World {
    /// Места 1…8 ангара. Список для экрана и для проверки команды один и тот же.
    pub fn hangar_ships(&self, me: ShipId, place: u32) -> impl Iterator<Item = &Ship> {
        let station = self.ships.get(&me).and_then(|s| s.docked) == Some(place);
        let star = self.planets.get(&place).map_or(0, |p| p.star);
        let mut here: Vec<&Ship> = self
            .ships
            .values()
            .filter(|s| s.id != me && !s.hyper)
            .filter(|s| {
                if station {
                    s.docked == Some(place)
                } else {
                    s.star == star && s.planet == Some(place)
                }
            })
            .collect();
        here.sort_by_key(|s| (s.list_pos, s.id));
        let garrison = (!station).then(|| self.garrison.get(&place)).flatten();
        here.into_iter()
            .chain(garrison.into_iter().flatten())
            .take(crate::drone::HANGAR_PLACES)
    }

    /// Корабль `id` гарнизона планеты, где стоит `me`, на время `f` — среди кораблей мира: в ангаре он виден наравне со
    /// стоящими там, и сканер, карточка и скрипты ищут его по номеру. Прочие корабли —
    /// просто `f`.
    pub fn with_garrison<R>(
        &mut self,
        me: ShipId,
        id: ShipId,
        f: impl FnOnce(&mut World) -> R,
    ) -> R {
        let place = (!self.ships.contains_key(&id))
            .then(|| self.ships.get(&me)?.planet)
            .flatten()
            .and_then(|p| {
                let at = self.garrison.get(&p)?.iter().position(|s| s.id == id)?;
                Some((p, at))
            });
        let Some((planet, at)) = place else {
            return f(self);
        };
        if let Some(list) = self.garrison.get_mut(&planet) {
            let ship = list.remove(at);
            self.ships.insert(id, ship);
        }
        let out = f(self);
        // Скрипт мог корабль убрать или выпустить с планеты — тогда в гарнизон он не возвращается.
        if self
            .ships
            .get(&id)
            .is_some_and(|s| s.planet == Some(planet))
            && let Some(ship) = self.ships.remove(&id)
        {
            let list = self.garrison.entry(planet).or_default();
            list.insert(at.min(list.len()), ship);
        }
        out
    }

    pub fn scan_check(&self, me: ShipId, target: ShipId) -> Result<(), Reject> {
        match self.scan_gate(me, target)? {
            true => Ok(()),
            false => Err(Reject::ScanImpossible),
        }
    }

    pub fn scan_gate(&self, me: ShipId, target: ShipId) -> Result<bool, Reject> {
        let i = self.ships.get(&me).ok_or(Reject::NoPlayer)?;
        let k = self.ships.get(&target).ok_or(Reject::ScanImpossible)?;
        // Запрет — первым, действует и на щелчок по себе.
        if self.scan_banned(me, target) {
            return Err(Reject::ScanImpossible);
        }
        if self.super_scan(i) {
            return self
                .scan_super(i, k)
                .map_err(|e| e.unwrap_or(Reject::ScanImpossible));
        }
        let power = self.scan_ready(i).ok_or(Reject::ScanImpossible)?;
        if k.id == me {
            return Ok(true);
        }
        self.scan_reach(i, k, power)
    }

    /// Правая кнопка: себя и свой транклюкатор — всегда; станцию и без годных сканера и радара — молча никогда;
    /// у прочих сперва дальность, потом сила сканера. `Ok(false)` — нельзя (доминатор), решает событие 18; запрет скана —
    /// после него ([`World::scan_banned`]).
    pub fn scan_gate_right(&self, me: ShipId, target: ShipId) -> Result<bool, Reject> {
        let i = self.ships.get(&me).ok_or(Reject::NoPlayer)?;
        let k = self.ships.get(&target).ok_or(Reject::ScanRefused)?;
        if k.id == me || self.own_drone(me, target) {
            return Ok(true);
        }
        if k.is_station() {
            return Err(Reject::ScanRefused);
        }
        if self.super_scan(i) {
            return self
                .scan_super(i, k)
                .map_err(|e| e.unwrap_or(Reject::ScanRefused));
        }
        let power = self.scan_ready(i).ok_or(Reject::ScanRefused)?;
        self.scan_reach(i, k, power)
    }

    /// Корабль «без скана» (`NoScanToShip(корабль, 1)`) или скан закрыт у игрока `me` (`NoScanToShip(1)`).
    pub(crate) fn scan_banned(&self, me: ShipId, target: ShipId) -> bool {
        self.ships.get(&target).is_some_and(|k| k.ai.no_scan)
            || self.ships.get(&me).is_some_and(|i| i.ai.scan_closed)
    }

    /// Транклюкатор `target`, хозяин которого — `me`.
    pub(crate) fn own_drone(&self, me: ShipId, target: ShipId) -> bool {
        self.ships.get(&target).is_some_and(|k| {
            k.look.label == LABEL_TRANCLUCATOR
                && k.ai.drone.as_ref().is_some_and(|d| d.master == me)
        })
    }

    fn scan_super(&self, i: &Ship, k: &Ship) -> Result<bool, Option<Reject>> {
        if k.id == i.id {
            return Ok(true);
        }
        let here = i.planet.is_some() && i.planet == k.planet
            || i.docked.is_some() && i.docked == k.docked;
        let far = !here && (k.x - i.x).hypot(k.y - i.y) > self.radar_reach(i);
        if k.star != i.star || k.hyper || i.hyper || far {
            return Err(Some(Reject::ScanOutRange));
        }
        if k.is_station() { Err(None) } else { Ok(true) }
    }

    /// Сила годного сканера при годном радаре.
    fn scan_ready(&self, i: &Ship) -> Option<f64> {
        let radar = i
            .gear
            .equipment
            .iter()
            .any(|x| x.kind == crate::ai::view::RADAR && x.installed && !x.broken);
        self.scan_power(i).filter(|_| radar)
    }

    /// Дальность, сила сканера, «можно ли читать» — общие для обеих кнопок.
    fn scan_reach(&self, i: &Ship, k: &Ship, power: f64) -> Result<bool, Reject> {
        // В одном ангаре дальность ни при чём: место в космосе у стоящих на планете прежнее.
        let here = i.planet.is_some() && i.planet == k.planet
            || i.docked.is_some() && i.docked == k.docked;
        let far = !here && (k.x - i.x).hypot(k.y - i.y) > View::new(self).radar_range(i);
        if k.star != i.star || k.hyper || i.hyper || far {
            return Err(Reject::ScanOutRange);
        }
        if k.look.label == LABEL_TRANCLUCATOR {
            return Ok(true);
        }
        let defense = ((1.0 - crate::ai::power::defense_k_of(self, k)) * 100.0).round_ties_even();
        if defense > power {
            return Err(Reject::ScanPowerLow);
        }
        if k.is_station() {
            return Ok(false);
        }
        if let Some(series) = dom_series(k).filter(|_| !self.own_script_faction(k.id)) {
            // Доминаторский сканер (владелец 5) той же серии.
            return Ok(i.gear.equipment.iter().any(|x| {
                x.kind == crate::birth::SCANNER
                    && x.installed
                    && !x.broken
                    && x.owner == 5
                    && x.dom_series == series
            }));
        }
        Ok(true)
    }
}
