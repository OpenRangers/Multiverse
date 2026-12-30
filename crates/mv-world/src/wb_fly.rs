//! Военная база летит к врагу и квота флагманов: пересчёт квоты флагманов по
//! расам пилотов и событие суток галактики «база с военными летит к доминаторской звезде». Тяг генераторов галактики и
//! звёзд у проверок нет (разовые `Su`, `Si`); генератор планеты тянут покупки военных.

use crate::ai::rng::ShipRng;
use crate::ai::view::{LABEL_DOMINATOR, LABEL_MILITARY, SIDE_DOMINATORS};
use crate::birth::Birth;
use crate::econ::{OWNER_EMPTY, rd, remap};
use crate::health::su;
use crate::model::*;
use crate::news::si;

/// Вид новости «военная база послана к вражеской звезде».
pub const NEWS_WB_TO_ENEMY: u8 = 45;
/// Созвездие 20 (скрытое).
const HIDDEN_SECTOR: u32 = 20;

pub fn flagship_quotas(aggr: u8, warriors: &[(usize, bool)]) -> [i32; 5] {
    flagship_quotas_with(&Default::default(), aggr, warriors)
}
fn flagship_quotas_with(
    rules: &crate::balance::Balance,
    aggr: u8,
    warriors: &[(usize, bool)],
) -> [i32; 5] {
    let r = rd(rules.deployment.quota / (f64::from(aggr) * 0.0625 + 0.5)).max(1);
    let (mut v, mut f) = ([0i32; 5], [0i32; 5]);
    for &(race, flag) in warriors.iter().filter(|w| w.0 < 5) {
        if flag {
            f[race] += 1;
        } else {
            v[race] += 1;
        }
    }
    let mut sum: i32 = v.iter().sum();
    let mut q = [0i32; 5];
    if sum < rules.deployment.warriors {
        return q;
    }
    for i in 0..5 {
        let whole = v[i] / r;
        q[i] = whole - f[i];
        v[i] -= whole * r;
        sum -= whole * r;
    }
    let mut extra = sum / r;
    if sum - extra * r >= rules.deployment.warriors {
        extra += 1;
    }
    // Обмен только при строго меньшем остатке — устойчивая сортировка по убыванию.
    let mut order = [0usize, 1, 2, 3, 4];
    order.sort_by(|a, b| v[*b].cmp(&v[*a]));
    for &i in order.iter().take(extra.clamp(0, 5) as usize) {
        q[i] += 1;
    }
    q
}

impl World {
    /// Корабль под скриптом: абсолютный приказ скрипта или запись в списке кораблей скрипта.
    fn scripted(&self, s: &Ship) -> bool {
        s.ai.script_absolute != 0
            || self
                .ai
                .script_ships
                .iter()
                .any(|b| b.ship == s.id && b.state > 0)
    }

    /// Военная база.
    fn is_wb(&self, s: &Ship) -> bool {
        s.is_station() && self.station_kind(s.id) == "WB"
    }

    /// Какая-то военная база в пути: звезда полёта задана, а база в гипере или ещё не в ней.
    pub fn wb_in_flight(&self) -> bool {
        self.ships.values().any(|s| {
            let z = s.ai.station_fly_to.0;
            self.is_wb(s) && z != 0 && (s.hyper || s.star != z)
        })
    }

    /// Пересчёт квот флагманов: военные со своим домом-планетой, кроме своих названий типа.
    pub fn flagship_quota_recount(&mut self) {
        // Байт читается и при выключенных правилах, тогда он 0 и `Р = 36`; у новой игры без своих правил
        // списка нет вовсе.
        let aggr = self.ai.rules.get(5).copied().unwrap_or(0);
        let warriors: Vec<(usize, bool)> = self
            .ships
            .values()
            .chain(self.garrison.values().flatten())
            .filter(|s| {
                s.look.label == LABEL_MILITARY
                    && s.ai.type_key.is_empty()
                    && self.planets.contains_key(&s.ai.home)
            })
            .map(|s| (s.race.clamp(0, 255) as usize, s.ai.sub_kind == 1))
            .collect();
        self.ai.ranger_quotas = flagship_quotas_with(&self.rules.balance, aggr, &warriors);
    }

    /// Шаг Г7 суток галактики (номер суток уже N+1): квоты флагманов при `(N + ЗГ) mod 7 = 0`, затем уровень галактики
    /// и событие военной базы.
    pub fn wb_galaxy_day(&mut self) {
        if (self.day as i32).wrapping_add(self.ai.seed) % self.rules.balance.deployment.interval
            == 0
        {
            self.flagship_quota_recount();
        }
        let previous = self.galaxy_tech;
        self.restore_galaxy_tech();
        if self.galaxy_tech != previous {
            let key = if self.galaxy_tech > previous {
                "Artefacts.ArtAnalyzer.TechLevelUp"
            } else {
                "Artefacts.ArtAnalyzer.TechLevelDown"
            };
            crate::ai::galaxy::analyzer_bubble(self, key, 0);
        }
        self.wb_fly_event();
    }

    /// Звёзды в порядке списка галактики (по номеру) с местом `i`.
    fn star_list(&self) -> Vec<StarId> {
        self.stars.keys().copied().collect()
    }

    /// `Su((ЗГ + i) · N · З_i)`.
    fn star_su(&self, i: usize, star: StarId) -> f64 {
        let n = self.day as i32;
        let zi = self.stars.get(&star).map_or(0, |s| s.seed);
        su(self
            .ai
            .seed
            .wrapping_add(i as i32)
            .wrapping_mul(n)
            .wrapping_mul(zi) as u32)
    }

    fn constellation_of(&self, star: StarId) -> Option<&crate::aidata::Constellation> {
        let c = self.stars.get(&star)?.ai.constellation;
        self.ai.constellations.iter().find(|x| x.id == c)
    }

    /// Звёзды созвездия звезды `star` (без созвездия — она одна).
    fn sector_stars(&self, star: StarId) -> Vec<StarId> {
        self.constellation_of(star)
            .map_or_else(|| vec![star], |c| c.stars.clone())
    }

    /// Самая быстрая исследовательская обитаемая планета звезды: ставка без множителя сложности, при
    /// равенстве — первая по списку.
    pub fn fastest_research_planet(&self, star: StarId) -> Option<PlanetId> {
        let st = self.stars.get(&star)?;
        let mut best: Option<(PlanetId, f64)> = None;
        for p in st.planets.iter().filter_map(|id| self.planets.get(id)) {
            if p.owner == OWNER_EMPTY {
                continue;
            }
            let rate = crate::econ::tech_rate(
                &self.rules.balance.economy,
                f64::from(p.size),
                p.econ.economy,
                p.race.clamp(0, 4) as usize,
                1,
            );
            if best.is_none_or(|b| rate > b.1) {
                best = Some((p.id, rate));
            }
        }
        best.map(|b| b.0)
    }

    /// Событие «военная база летит к врагу». Возвращает базу, если событие сработало.
    pub fn wb_fly_event(&mut self) -> Option<ShipId> {
        let n = self.day;
        if n < self.rules.balance.deployment.start
            || !n.is_multiple_of(self.rules.balance.deployment.period)
            || self.wb_in_flight()
        {
            return None;
        }
        let zg = self.ai.seed;
        let battles = self.stars.values().filter(|s| s.ai.battle).count() as i32;
        if su(zg.wrapping_mul(n as i32).wrapping_add(battles) as u32)
            < self.rules.balance.deployment.skip
        {
            return None;
        }
        let stars = self.star_list();
        // 2. База.
        let mut base = None;
        for (i, &star) in stars.iter().enumerate() {
            let mut wbs: Vec<&Ship> = self
                .ships
                .values()
                .filter(|s| s.star == star && self.is_wb(s))
                .collect();
            if wbs.is_empty() {
                continue;
            }
            // Доминаторы созвездия — в счёте звезды: корабли в обычном космосе.
            let sector = self.sector_stars(star);
            let doms = self.ships.values().any(|s| {
                sector.contains(&s.star) && s.look.label == LABEL_DOMINATOR && s.in_space()
            });
            if doms || self.star_su(i, star) < self.rules.balance.deployment.hold {
                continue;
            }
            wbs.sort_by_key(|s| s.list_pos);
            if let Some(b) = wbs
                .iter()
                .find(|s| s.ai.station_fly_to.0 == 0 && !self.scripted(s))
            {
                base = Some(b.id);
                break;
            }
        }
        let base = base?;
        // 3. Баз меньше двух.
        if self.ships.values().filter(|s| self.is_wb(s)).count()
            < self.rules.balance.deployment.bases
        {
            return None;
        }
        let home = self.ships.get(&base)?.star;
        // 4. Цель.
        let t = f64::from(crate::shopdata::tech_level(self));
        let need = f64::from(rd(remap(
            t,
            self.rules.balance.deployment.tech_min,
            self.rules.balance.deployment.tech_max,
            self.rules.balance.deployment.need_min,
            self.rules.balance.deployment.need_max,
        )));
        let mut target = None;
        for (i, &star) in stars.iter().enumerate() {
            let Some(st) = self.stars.get(&star) else {
                continue;
            };
            let open = self
                .constellation_of(star)
                .is_some_and(|c| c.visible && c.id != HIDDEN_SECTOR);
            if !open || st.ai.control[0] != SIDE_DOMINATORS {
                continue;
            }
            let sector = self.sector_stars(star);
            if self
                .ships
                .values()
                .any(|s| sector.contains(&s.star) && self.is_wb(s))
            {
                continue;
            }
            // Все корабли списка — доминаторы в обычном космосе: один на планете или в гипере закрывает звезду (Ч-55).
            let here: Vec<&Ship> = self.ships.values().filter(|s| s.star == star).collect();
            if here.len() < self.rules.balance.deployment.enemies
                || (here.iter())
                    .any(|s| s.look.label != LABEL_DOMINATOR || !crate::targets::in_space(s))
            {
                continue;
            }
            let aimed = self
                .ships
                .values()
                .any(|s| self.is_wb(s) && s.ai.station_fly_to.0 == star)
                || self
                    .ai
                    .groups
                    .iter()
                    .any(|g| g.route.get(3).is_some_and(|r| r.obj == star));
            if aimed || self.star_su(i, star) < self.rules.balance.deployment.cancel {
                continue;
            }
            if self.star_dist(home, star).is_none_or(|d| d < need) {
                continue;
            }
            target = Some(star);
            break;
        }
        let target = target?;
        // 5. Планета закупки.
        let pid = self.fastest_research_planet(home)?;
        let p = self.planets.get(&pid)?.clone();
        if !(0..=4).contains(&p.owner) {
            return None;
        }
        // 6. Военные.
        let zp = p.seed;
        let count = si(
            self.rules.balance.deployment.count_min,
            self.rules.balance.deployment.count_max,
            (n as i32).wrapping_mul(zp) as u32,
        );
        let race = p.race.clamp(0, 4) as usize;
        let mut rng = ShipRng(p.ai.rng);
        for k in 1..=count {
            let flagship = k == 1 && self.ai.ranger_quotas[race] > 0;
            let b = Birth::Warrior { flagship };
            // Бюджет обоих — 200 %.
            let limit = Some((u32::MAX, self.rules.balance.deployment.funds));
            let id = self.birth_with(&p, &mut rng, b, limit);
            self.warrior_to_base(id, pid, base);
        }
        if let Some(pp) = self.planets.get_mut(&pid) {
            pp.ai.rng = rng.0;
        }
        // 7. База.
        let go = n as i32
            + si(
                self.rules.balance.deployment.delay_min,
                self.rules.balance.deployment.delay_max,
                (n as i32).wrapping_add(zp) as u32,
            );
        let wb = self.ships.get_mut(&base)?;
        wb.ai.station_fly_to = (target, go);
        let name = wb.name.clone();
        // 8. Новость.
        let subs = [
            ("WB", name),
            ("WBStar", self.star_name(home)),
            ("WBSector", self.sector_name(home)),
            ("StarEnemy", self.star_name(target)),
            ("SectorEnemy", self.sector_name(target)),
            ("Date", self.date_text(i64::from(go))),
        ];
        let off = zg.wrapping_mul((n / self.rules.balance.voyage.shift) as i32);
        self.galaxy_news(
            NEWS_WB_TO_ENEMY,
            "GalaxyNews.WBGoToEnemyStar.Create",
            off,
            &subs,
            true,
        );
        self.script_log.push(format!(
            "вид 45: военная база {base} летит к звезде {target}"
        ));
        Some(base)
    }

    /// Купленный военный — у базы: точка базы, не на планете, пристыкован, в конец списка звезды; дом —
    /// планета закупки.
    fn warrior_to_base(&mut self, id: ShipId, planet: PlanetId, base: ShipId) {
        let from_garrison = self.garrison.get_mut(&planet).and_then(|list| {
            let pos = list.iter().position(|s| s.id == id)?;
            Some(list.remove(pos))
        });
        if self.garrison.get(&planet).is_some_and(Vec::is_empty) {
            self.garrison.remove(&planet);
        }
        let Some(mut s) = from_garrison.or_else(|| self.ships.remove(&id)) else {
            return;
        };
        let Some(b) = self.ships.get(&base) else {
            self.ships.insert(id, s);
            return;
        };
        s.star = b.star;
        s.x = b.x;
        s.y = b.y;
        s.planet = None;
        s.docked = Some(base);
        s.order = Order::none();
        s.ai.home = planet;
        s.list_pos = self.next_list_pos;
        self.next_list_pos += 1;
        self.ships.insert(id, s);
    }
}
