use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::ai::rng::ShipRng;
use crate::ai::view::{
    FORBIDDEN_CONSTELLATION, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT,
    OWNER_PIRATES, SIDE_COALITION, SIDE_PIRATES, View,
};
use crate::model::*;
use crate::talk::yellow;

/// Проекты 0…10: имя в ключах `Investment.<имя>` и время повтора, сутки.
pub const PROJECTS: [(&str, i32); 11] = [
    ("CreateRC", 100),
    ("CreatePB", 400),
    ("CreateWB", 300),
    ("CreateSB", 200),
    ("CreateBK", 350),
    ("CreateMC", 250),
    ("RangersSubsidy", 150),
    ("PiratesSubsidy", 220),
    ("TransportSubsidy", 40),
    ("LostSubsidy", 50),
    ("WarSubsidy", 70),
];
/// `c_вида` пробы звезды проектов 0…5.
const C_STAR: [u32; 6] = [7281, 113_223, 17_823, 11_123, 9_112_323, 1_123_087];
/// Зерно цены `a · b` (плюс генерация звезды у 0…5, планеты у 10).
const PRICE_SEED: [(u32, u32); 11] = [
    (1171, 13),
    (1171, 14),
    (1171, 15),
    (1172, 16),
    (1173, 17),
    (1174, 18),
    (1_123_475, 19),
    (1_175_234, 20),
    (117_627, 21),
    (1_177_961, 22),
    (1178, 23),
];
/// Вид новости проектов 6…10.
const NEWS_INVEST: u8 = 42;

/// `Si[a, b](z)`.
fn si(a: i64, b: i64, z: u32) -> i64 {
    if b < a {
        return a;
    }
    (u64::from(z) % (b - a + 1) as u64) as i64 + a
}

/// `Su(z) = Si[1, 1000](z) / 1000`.
fn su(z: u32) -> f64 {
    f64::from(z % 1000 + 1) / 1000.0
}

/// Предложенный проект: вид 0…10, звезда новой станции (0…5), планета обороны (10), цена.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Project {
    pub kind: usize,
    pub star: StarId,
    pub planet: PlanetId,
    pub price: i64,
}

/// Сдвиг отношений к игроку после проекта: планеты коалиции, рейнджеры, транспорты, лайнеры, дипломаты коалиции и
/// пираты коалиционных владельцев (убыль — до 20, ниже не опускает).
#[derive(Clone, Copy, Default)]
struct Rel {
    planets: i32,
    rangers: i32,
    transports: i32,
    liners: i32,
    diplomats: i32,
    pirates: i32,
}

impl Rel {
    /// «Мирные корабли коалиции» — рейнджеры, транспорты, лайнеры, дипломаты.
    fn peaceful(planets: i32, ships: i32, pirates: i32) -> Rel {
        Rel {
            planets,
            rangers: ships,
            transports: ships,
            liners: ships,
            diplomats: ships,
            pirates,
        }
    }
}

/// Отношение `r` со сдвигом `d`: прибавка — до 100 (обаяние — заранее, в
/// [`World::charm_up`]); убыль — не ниже `floor` (уже ниже — не меняется; `floor` 20 — режим 4, 0 — режим 3).
fn shift(r: u8, d: i32, floor: i32) -> u8 {
    let r = i32::from(r);
    let v = if d >= 0 {
        r + d
    } else {
        (r + d).max(r.min(floor))
    };
    v.clamp(0, 100) as u8
}

fn coalition(owner: i32) -> bool {
    (0..=4).contains(&owner)
}

impl World {
    /// Прибавка `d > 0` к отношению к рейнджеру номер `i` с его обаянием `о`:
    /// `d + Round(о · d · 0,2)`; убыль — как есть.
    fn charm_up(&self, i: usize, d: i32) -> i32 {
        let charm = self
            .ai
            .ranger_ids
            .get(i)
            .and_then(|id| self.ships.get(id))
            .map_or(0, |s| crate::ai::buy::skill_of(self, s, 4));
        if d > 0 && charm > 0 {
            d + crate::econ::rd(f64::from(charm) * f64::from(d) * self.rules.balance.invest.charm)
        } else {
            d
        }
    }

    /// Бой с пиратами в звезде: признак боя и клановый пират — вид «пират», владелец 7 — в
    /// обычном космосе звезды, не своей фракции скрипта (положение 9).
    fn pirate_battle(&self, star: StarId) -> bool {
        self.stars.get(&star).is_some_and(|z| z.ai.battle)
            && self.ships.values().any(|x| {
                x.star == star
                    && x.look.label == LABEL_PIRATE
                    && x.owner == OWNER_PIRATES
                    && !x.hyper
                    && x.planet.is_none()
                    && x.docked.is_none()
                    && x.ai.standing != 9
            })
    }

    fn invest_stations(&self, stars: &[StarId], kind: Option<u8>) -> usize {
        stars.iter().map(|&star| self.stations_in(star, kind)).sum()
    }

    /// Проекты, которые бизнес-центр `st` предлагает игроку `sid` сегодня, по порядку видов.
    pub fn invest_offers(&self, sid: ShipId, st: ShipId) -> Vec<Project> {
        let (Some(s), Some(bk)) = (self.ships.get(&sid), self.ships.get(&st)) else {
            return Vec::new();
        };
        let n = self.day;
        let v = View::new(self);
        let x = self.galaxy_money(crate::money::Size::Huge, s.race.clamp(0, 4) as u8);
        let (_, coal, _) = self.star_sides();
        let probe = |c: u32| {
            su((n / self.rules.balance.invest.period)
                .wrapping_add(bk.seed)
                .wrapping_add(c))
        };
        let mut out = Vec::new();
        let projects = &self.rules.balance.projects;
        for (kind, &repeat) in projects.repeat.iter().enumerate() {
            let last = s.ai.invest_days.get(kind).copied().unwrap_or(0);
            if (n as i32).saturating_sub(last) < repeat {
                continue;
            }
            let (a, b) = PRICE_SEED[kind];
            let base = a.wrapping_mul(b);
            let (star, planet, z) = match kind {
                0..=5 => {
                    let label = 6 + kind as u8;
                    let have = self.ship_total(label);
                    if have as f64 > projects.share[kind] * coal as f64 {
                        continue;
                    }
                    let Some(z) = self.invest_star(&v, s, bk, kind) else {
                        continue;
                    };
                    let zs = self.stars.get(&z).map_or(0, |x| x.seed as u32);
                    (z, 0, base.wrapping_add(zs))
                }
                6 => {
                    let rated =
                        self.ai.ranger_ids.len() + usize::from(!self.ai.ranger_ids.contains(&sid));
                    if rated < self.rules.balance.invest.rated
                        || probe(16_689) < self.rules.balance.invest.skip_ranger
                    {
                        continue;
                    }
                    (0, 0, base)
                }
                7 if probe(5789) < self.rules.balance.invest.skip_pirate => continue,
                8 if probe(23_739) < self.rules.balance.invest.skip_trader => continue,
                7..=9 => (0, 0, base),
                _ => {
                    let Some(p) = self.invest_planet(s, bk) else {
                        continue;
                    };
                    let zp = self.planets.get(&p).map_or(0, |x| x.seed as u32);
                    (0, p, base.wrapping_add(zp))
                }
            };
            let (div, mult) = projects.price[kind];
            let (lo, hi) = (x / div, x * mult);
            out.push(Project {
                kind,
                star,
                planet,
                price: si(lo, hi, z),
            });
        }
        out
    }

    /// Звезда новой станции проекта `kind` 0…5: обход звёзд по расстоянию от звезды игрока по кругу в
    /// `[1, звёзд − 1]` с `k0 = Si[1, звёзд − 1](зерно BK + ЗГ + N div 60 + 1743 + 731·вид)`; лучший счёт ≥ 0, при
    /// равенстве — более поздняя в обходе.
    fn invest_star(&self, v: &View, s: &Ship, bk: &Ship, kind: usize) -> Option<StarId> {
        let list = v.stars_by_dist(s.star);
        let cnt = list.len();
        if cnt < self.rules.balance.invest.stars {
            return None;
        }
        let z0 = bk
            .seed
            .wrapping_add(self.ai.seed as u32)
            .wrapping_add(self.day / self.rules.balance.invest.location_days)
            .wrapping_add(1743)
            .wrapping_add(731 * kind as u32);
        let mut k = si(1, cnt as i64 - 1, z0) as usize;
        let players = self.player_stars();
        let mut best = None;
        let mut top = 0i64;
        for _ in 1..cnt {
            k = if k + 1 >= cnt { 1 } else { k + 1 };
            if let Some(score) = self.invest_star_score(s, bk, kind, list[k], &players)
                && score >= top
            {
                best = Some(list[k]);
                top = score;
            }
        }
        best
    }

    /// Звезда годна для станции проекта `kind` — её счёт `min(40, дней без игрока) + 200 − Si[1, 50](зерно
    /// звезды) − 10 · станций вида в созвездии − станций в звезде − Round(расстояние)`; `None` — не годна.
    fn invest_star_score(
        &self,
        s: &Ship,
        bk: &Ship,
        kind: usize,
        star: StarId,
        players: &[StarId],
    ) -> Option<i64> {
        let st = self.stars.get(&star)?;
        let probe = bk
            .seed
            .wrapping_add(st.seed as u32)
            .wrapping_add(self.day / self.rules.balance.invest.location_days)
            .wrapping_add(C_STAR[kind]);
        if su(probe) < self.rules.balance.invest.skip_star {
            return None;
        }
        let c = st.ai.constellation;
        let sector = self.ai.constellations.iter().find(|x| x.id == c)?;
        if c == FORBIDDEN_CONSTELLATION || !sector.visible {
            return None;
        }
        let label = 6 + kind as u8;
        let own = self.sector_stations(sector, Some(label));
        if own > 0 || self.sector_stations(sector, None) >= sector.stars.len() {
            return None;
        }
        let here = self.invest_stations(&[star], None);
        let cap = if kind == 0 {
            self.rules.balance.invest.cap_centre
        } else {
            self.rules.balance.invest.cap
        };
        if self.invest_stations(&[star], Some(label)) > 0 || here > cap {
            return None;
        }
        if st.ai.ship_counts[0] > 0 || st.ai.faction {
            return None;
        }
        let side = st.ai.control[0];
        if !(side == SIDE_COALITION || (kind == 1 && side == SIDE_PIRATES)) {
            return None;
        }
        if kind != 1 && self.pirate_battle(star) {
            return None;
        }
        if players.contains(&star) || st.days_without_player < self.rules.balance.invest.absence {
            return None;
        }
        let dist = self
            .star_dist(s.star, star)
            .unwrap_or(0.0)
            .round_ties_even() as i64;
        Some(
            i64::from(
                st.days_without_player
                    .min(self.rules.balance.invest.absence_max),
            ) + self.rules.balance.invest.base
                - si(1, self.rules.balance.invest.noise, st.seed as u32)
                - self.rules.balance.invest.station_penalty * own as i64
                - here as i64
                - dist,
        )
    }

    /// Планета обороны: обход всех планет галактики по кругу с `k0 = Si[0, планет − 1](зерно BK +
    /// ЗГ + N div 60 + 174 313 + 73 163·10)`, первой — следующая за `k0`, последней — она сама; коалиционная, не главная
    /// пиратская, проба `Su(зерно BK + генерация планеты + N div 60 + 5889) ≥ 0,9`; сторона и фракция звезды не смотрятся.
    /// Лучший — счёт [`World::invest_planet_score`] ≥ 0, при равенстве — более поздняя в обходе.
    fn invest_planet(&self, s: &Ship, bk: &Ship) -> Option<PlanetId> {
        let order: Vec<PlanetId> = if self.ai.planet_order.is_empty() {
            self.planets.keys().copied().collect()
        } else {
            self.ai.planet_order.clone()
        };
        let cnt = order.len();
        if cnt == 0 {
            return None;
        }
        let z0 = bk
            .seed
            .wrapping_add(self.ai.seed as u32)
            .wrapping_add(self.day / self.rules.balance.invest.location_days)
            .wrapping_add(174_313)
            .wrapping_add(73_163 * 10);
        let mut k = si(0, cnt as i64 - 1, z0) as usize;
        let players = self.player_stars();
        let mut best = None;
        let mut top = 0i64;
        for _ in 0..cnt {
            k = (k + 1) % cnt;
            if let Some(score) = self.invest_planet_score(s, bk, order[k], &players)
                && score >= top
            {
                best = Some(order[k]);
                top = score;
            }
        }
        best
    }

    /// Счёт планеты обороны: `min(40, дней без игрока) + 200 − Si[1, 50](генерация планеты) − 10 · воинов
    /// планеты − Round(расстояние)`; `None` — не годна.
    fn invest_planet_score(
        &self,
        s: &Ship,
        bk: &Ship,
        pid: PlanetId,
        players: &[StarId],
    ) -> Option<i64> {
        let p = self.planets.get(&pid)?;
        if !coalition(p.owner) || p.ai.main_pirate {
            return None;
        }
        let probe = bk
            .seed
            .wrapping_add(p.seed as u32)
            .wrapping_add(self.day / self.rules.balance.invest.location_days)
            .wrapping_add(5889);
        if su(probe) < self.rules.balance.invest.skip_planet {
            return None;
        }
        let st = self.stars.get(&p.star)?;
        let sector = self
            .ai
            .constellations
            .iter()
            .find(|x| x.id == st.ai.constellation)?;
        if !sector.visible
            || st.ai.ship_counts[0] > 0
            || self.pirate_battle(p.star)
            || players.contains(&p.star)
            || st.days_without_player < self.rules.balance.invest.absence
        {
            return None;
        }
        let warriors = self
            .ships
            .values()
            .chain(self.garrison.values().flatten())
            .filter(|x| x.look.label == LABEL_MILITARY && x.ai.home == pid)
            .count() as i64;
        let dist = self
            .star_dist(s.star, p.star)
            .unwrap_or(0.0)
            .round_ties_even() as i64;
        Some(
            i64::from(
                st.days_without_player
                    .min(self.rules.balance.invest.absence_max),
            ) + self.rules.balance.invest.base
                - si(1, self.rules.balance.invest.noise, p.seed as u32)
                - self.rules.balance.invest.soldier_penalty * warriors
                - dist,
        )
    }

    /// Подстановки проекта: `<Star>` (звезда станции или планеты обороны), `<Planet>`, `<Money>` — цена.
    fn invest_subs(&self, t: &str, o: &Project) -> String {
        let planet = self.planets.get(&o.planet);
        let star = planet.map_or(o.star, |p| p.star);
        t.replace("<Star>", &yellow(&self.star_name(star)))
            .replace(
                "<Planet>",
                &yellow(&planet.map(|p| p.name.clone()).unwrap_or_default()),
            )
            .replace("<Money>", &crate::talk::yellow(&o.price.to_string()))
    }

    /// Шаги раздела инвестиций (`Investment`): список, заказ проекта, «нет»; `None` — не отсюда.
    pub(super) fn invest_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let pre = "FormRuins.BK.Investment.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let (text, answers) = match sec {
            Sec::Invest => self.invest_view(sid, st),
            Sec::InvestNo => (self.lines(&format!("{pre}BKAfterPlayerNo")), menu(self)),
            // Проект уже не тот, что в строке: другая звезда, планета или цена — заказ не исполняется.
            Sec::InvestFor(shown) if !self.invest_offers(sid, st).contains(shown) => {
                return Some(self.section_taken(sid, st, Sec::Invest));
            }
            Sec::InvestYes(kind) | Sec::InvestFor(Project { kind, .. }) => {
                let money = self.ships.get(&sid).map_or(0, |s| i64::from(s.ai.money));
                let o = self
                    .invest_offers(sid, st)
                    .into_iter()
                    .find(|o| o.kind == *kind && o.price <= money)?;
                let t = self.invest_apply(sid, st, o);
                (
                    self.lines(&format!("{pre}BKAfterInvestment"))
                        .replace("<InvestmentText>", &t),
                    menu(self),
                )
            }
            _ => return None,
        };
        Some(StationTalk {
            station: st,
            text: self.fill(sid, st, &text),
            answers,
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        })
    }

    /// Список проектов: `BK.Investment.BK`, `<BKInvestment>` — блоки `BKInvestment` с названием проекта; ответ
    /// на каждый — `PlayerInvestment` с `Investment.<имя>.PlayerSend` (серый при нехватке денег), и «нет».
    fn invest_view(&self, sid: ShipId, st: ShipId) -> (String, Vec<TalkLine>) {
        let pre = "FormRuins.BK.Investment.";
        let money = self.ships.get(&sid).map_or(0, |s| i64::from(s.ai.money));
        let mut blocks = Vec::new();
        let mut answers = Vec::new();
        for o in self.invest_offers(sid, st) {
            let name = PROJECTS[o.kind].0;
            let full = self.invest_subs(&self.lines(&format!("Investment.{name}.Name")), &o);
            blocks.push(
                self.lines(&format!("{pre}BKInvestment"))
                    .replace("<InvestmentFullName>", &full),
            );
            let short = self.invest_subs(&self.lines(&format!("Investment.{name}.PlayerSend")), &o);
            let label = self
                .lines(&format!("{pre}PlayerInvestment"))
                .replace("<InvestmentShortName>", &short);
            let act = (o.price <= money).then_some(Sec::InvestFor(o));
            answers.push(self.section_line(answers.len() as u32, &label, act));
        }
        let no = self.lines(&format!("{pre}PlayerNo"));
        answers.push(self.section_line(answers.len() as u32, &no, Some(Sec::InvestNo)));
        let text = self
            .lines(&format!("{pre}BK"))
            .replace("<BKInvestment>", &blocks.join("\r\n"));
        (text, answers)
    }

    /// Сдвиг отношений к игроку (место `ri` в списке рейнджеров) — планет коалиции и кораблей по `r`; прибавки — с
    /// обаянием, корабли под скриптом пропускаются. Сдвиг планет
    /// пишет событие `GlobalChangeToPlayerReputation` `[2, величина, 31]`; корабли событий не
    /// пишут.
    fn invest_relations(&mut self, ri: Option<usize>, r: Rel) {
        let Some(i) = ri else {
            return;
        };
        if r.planets > 0 {
            self.reputation_event(2, r.planets, 31);
        }
        let r = Rel {
            planets: self.charm_up(i, r.planets),
            rangers: self.charm_up(i, r.rangers),
            transports: self.charm_up(i, r.transports),
            liners: self.charm_up(i, r.liners),
            diplomats: self.charm_up(i, r.diplomats),
            pirates: self.charm_up(i, r.pirates),
        };
        if r.planets != 0 {
            for p in self.planets.values_mut() {
                if coalition(p.owner)
                    && let Some(x) = p.ai.relations.get_mut(i)
                {
                    *x = shift(*x, r.planets, self.rules.balance.invest.floor);
                }
            }
        }
        let scripted: Vec<ShipId> = self
            .ships
            .values()
            .filter(|s| self.script_led(s))
            .map(|s| s.id)
            .collect();
        for s in self.ships.values_mut() {
            if !coalition(s.owner) || scripted.contains(&s.id) {
                continue;
            }
            let d = match s.look.label {
                LABEL_RANGER => r.rangers,
                LABEL_TRANSPORT => match s.ai.sub_kind {
                    0 => r.transports,
                    1 => r.liners,
                    _ => r.diplomats,
                },
                LABEL_PIRATE => r.pirates,
                _ => 0,
            };
            if d != 0
                && let Some(x) = s.ai.relations.get_mut(i)
            {
                *x = shift(*x, d, self.rules.balance.invest.floor);
            }
        }
    }

    /// Заказ проекта `o` игроком `sid` у бизнес-центра `st`: день заказа, деньги − цена, дело
    /// проекта, новость; итог — текст `Investment.<имя>.Text` с подстановками.
    fn invest_apply(&mut self, sid: ShipId, st: ShipId, o: Project) -> String {
        let n = self.day;
        let name = PROJECTS[o.kind].0;
        let Some(s) = self.ships.get_mut(&sid) else {
            return String::new();
        };
        s.ai.money = (i64::from(s.ai.money) - o.price).max(0) as u32;
        if let Some(d) = s.ai.invest_days.get_mut(o.kind) {
            *d = n as i32;
        }
        let (player, pirate, home) = (s.name.clone(), s.owner == OWNER_PIRATES, s.star);
        // Достижение — за станции коалиции; пиратская база и субсидии не считаются.
        if matches!(o.kind, 0 | 2..=5) {
            self.ach_add(sid, "RUINS", 1);
        }
        let bk = self
            .ships
            .get(&st)
            .map(|x| x.name.clone())
            .unwrap_or_default();
        let ri = self.ai.ranger_ids.iter().position(|r| *r == sid);
        let mut subs: Vec<(&str, String)> = vec![
            ("Player", player.clone()),
            ("BK", bk),
            ("Money", o.price.to_string()),
        ];
        let mut key = format!("Investment.{name}.Text");
        match o.kind {
            0..=5 => {
                let id = self.place_station(6 + o.kind as u8, o.star, home);
                let bank_seed = self.ships.get(&st).map_or(0, |b| b.seed);
                self.station_news(id, o.star, bank_seed as i32);
                self.recount_ship_types();
                self.recount_quest_ships();
                let (sname, seed) = self
                    .ships
                    .get(&id)
                    .map_or((String::new(), 0), |x| (x.name.clone(), x.seed));
                subs.push(("Name", sname));
                subs.push(("Star", self.star_name(o.star)));
                match o.kind {
                    0 => {
                        let exp = si(
                            self.rules.balance.invest.exp_min,
                            self.rules.balance.invest.exp_max,
                            seed,
                        );
                        if let Some(s) = self.ships.get_mut(&sid) {
                            s.ai.exp += exp;
                            s.ai.free_exp += exp;
                        }
                        subs.push(("Point", exp.to_string()));
                        let rel = Rel {
                            planets: self.rules.balance.invest.centre_planets,
                            rangers: self.rules.balance.invest.centre_rangers,
                            ..Rel::default()
                        };
                        self.invest_relations(ri, rel);
                    }
                    1 => {
                        // Пиратская база: фэяне, гаальцы −30 и малоки, люди −10 — режим 4 «не ниже 20»; пеленги +20
                        // (с обаянием) — по владельцу планеты; события `[4, 30, 24]`, `[4, 10, 5]`, `[2, 20, 2]`.
                        if let Some(i) = ri {
                            let up = self.charm_up(i, self.rules.balance.invest.pirate_up);
                            for p in self.planets.values_mut() {
                                if !coalition(p.owner) {
                                    continue;
                                }
                                let d = match p.owner {
                                    1 => up,
                                    3 | 4 => -self.rules.balance.invest.pirate_major,
                                    _ => -self.rules.balance.invest.pirate_minor,
                                };
                                if let Some(x) = p.ai.relations.get_mut(i) {
                                    *x = shift(*x, d, self.rules.balance.invest.floor);
                                }
                            }
                            self.reputation_event(4, self.rules.balance.invest.pirate_major, 24);
                            self.reputation_event(4, self.rules.balance.invest.pirate_minor, 5);
                            self.reputation_event(2, self.rules.balance.invest.pirate_up, 2);
                        }
                    }
                    2 => {
                        if pirate {
                            key = format!("Investment.{name}.TextAlt");
                        } else {
                            let pts = si(
                                self.rules.balance.invest.points_min,
                                self.rules.balance.invest.points_max,
                                seed,
                            ) as u32;
                            let ready = self
                                .ships
                                .get_mut(&sid)
                                .is_some_and(|s| self.rules.balance.rank.add_rank_points(s, pts));
                            if ready {
                                self.rank_ready_message(sid);
                            }
                            subs.push(("Point", pts.to_string()));
                        }
                        self.invest_relations(
                            ri,
                            Rel::peaceful(
                                self.rules.balance.invest.military_planets,
                                self.rules.balance.invest.military_ships,
                                -self.rules.balance.invest.military_pirates,
                            ),
                        );
                    }
                    3 => {
                        let rel = Rel {
                            rangers: self.rules.balance.invest.science_rangers,
                            ..Rel::default()
                        };
                        self.invest_relations(ri, rel);
                    }
                    4 => {
                        let rel = Rel {
                            transports: self.rules.balance.invest.bank_transports,
                            liners: self.rules.balance.invest.bank_liners,
                            ..Rel::default()
                        };
                        self.invest_relations(ri, rel);
                    }
                    _ => self.invest_relations(
                        ri,
                        Rel::peaceful(0, self.rules.balance.invest.medical_ships, 0),
                    ),
                }
            }
            6 => {
                // Рейнджеры в рейтинге, не игроки, богатство ≤ среднего капитала; первый в списке (индекс 0) — не
                // проверяется вовсе.
                let avg = i64::from(self.ai.avg_capital);
                let got: Vec<ShipId> = self
                    .ai
                    .ranger_ids
                    .iter()
                    .skip(1)
                    .copied()
                    .filter(|id| {
                        self.ships.get(id).is_some_and(|x| {
                            !(x.human || x.player.is_some())
                                && i64::from(self.ship_measures(x).wealth) <= avg
                        })
                    })
                    .collect();
                let each = (o.price as f64 / got.len().max(1) as f64).round_ties_even() as i64;
                for id in got {
                    if let Some(x) = self.ships.get_mut(&id) {
                        x.ai.money = (i64::from(x.ai.money) + each).min(i64::from(u32::MAX)) as u32;
                    }
                }
            }
            7 | 8 => {
                let label = if o.kind == 7 {
                    LABEL_PIRATE
                } else {
                    LABEL_TRANSPORT
                };
                let got: Vec<ShipId> = self
                    .ships
                    .values()
                    .filter(|x| x.look.label == label)
                    .map(|x| x.id)
                    .collect();
                // Делитель — статистика кораблей вида: только в обычном
                // пространстве, без гипера; платят всем кораблям вида.
                let counted = self.ship_total(label);
                let each = o.price / counted.max(1) as i64;
                for id in got {
                    if let Some(x) = self.ships.get_mut(&id) {
                        x.ai.money = (i64::from(x.ai.money) + each).min(i64::from(u32::MAX)) as u32;
                    }
                }
            }
            9 => self.invest_relations(
                ri,
                Rel::peaceful(
                    self.rules.balance.invest.lost_planets,
                    self.rules.balance.invest.lost_ships,
                    -self.rules.balance.invest.lost_pirates,
                ),
            ),
            _ => {
                let Some(p) = self.planets.get(&o.planet).cloned() else {
                    return String::new();
                };
                let count = si(
                    self.rules.balance.invest.guard_min,
                    self.rules.balance.invest.guard_max,
                    (p.seed as u32).wrapping_add(n / self.rules.balance.invest.location_days),
                );
                let mut rng = ShipRng(p.ai.rng);
                let mut names = Vec::new();
                for _ in 0..count {
                    let b = crate::birth::Birth::Warrior { flagship: false };
                    let id = self.birth(&p, &mut rng, b);
                    let ship = self.ships.get_mut(&id);
                    let ship = match ship {
                        Some(x) => Some(x),
                        None => self.garrison.values_mut().flatten().find(|x| x.id == id),
                    };
                    if let Some(x) = ship {
                        x.name = format!("{} {player}", x.name);
                        names.push(x.name.clone());
                    }
                }
                if let Some(pp) = self.planets.get_mut(&o.planet) {
                    pp.ai.rng = rng.0;
                    if let Some(x) = ri.and_then(|i| pp.ai.relations.get_mut(i)) {
                        *x = shift(*x, self.rules.balance.invest.home, 0);
                    }
                }
                self.invest_relations(
                    ri,
                    Rel {
                        planets: self.rules.balance.invest.defence_planets,
                        pirates: -self.rules.balance.invest.defence_pirates,
                        ..Rel::default()
                    },
                );
                subs.push(("Count", count.to_string()));
                subs.push(("Planet", p.name.clone()));
                subs.push(("Star", self.star_name(p.star)));
                subs.push(("ShipsName", names.join("\r\n")));
            }
        }
        // Новость вида 42 «с сообщением» — у проектов 6…10 (0…5 дают новость 41 при создании станции); сдвиг варианта —
        // `проект + (N div 10) · ЗК бизнес-центра`, 32 бита по кругу.
        if o.kind >= 6 {
            let seed = self.ships.get(&st).map_or(0, |b| b.seed);
            let offset = (o.kind as u32)
                .wrapping_add((self.day / self.rules.balance.desk.period).wrapping_mul(seed))
                as i32;
            self.galaxy_news(
                NEWS_INVEST,
                &format!("Investment.{name}.GalaxyMessage"),
                offset,
                &subs,
                true,
            );
        }
        let mut t = self.lines(&key);
        for (tag, v) in &subs {
            t = t.replace(&format!("<{tag}>"), &yellow(v));
        }
        t
    }
}
