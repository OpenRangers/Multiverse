//! Купить карту в правительстве планеты.
//!
//! - Созвездие `С` — первое по порядку списка созвездий галактики: само созвездие звезды игрока или имеющее с ним общий
//!   отрезок контура (первый список контура; концы совпадают в любом направлении с точностью 0,1 по `x` и `y`),
//!   невидимое, id ≠ 20. Поле «соседи» не используется. Нет `С` — нет ответа.
//! - Цена `Ц = ((min(Б div 40, большие(м)) + 50) div 10) · 10`: `Б` — богатство игрока (поле корабля), `м` — владелец
//!   планеты.
//! - «Да» (при деньгах ≥ `Ц`): деньги −`Ц`, `С` видимо — одно на галактику (кооператив: открывается всем).
//! - Варианты текстов `GovAsk`, `GovAfterOk`, `GovAfterNo` — `Si[0, n − 1]((N + офсет) div 10)`, офсет
//!   `(N div 10)·ЗП + c` ([`World::map_picks`]); тексты, имя созвездия и звук `Sound.Sell` — клиент.
//! - После покупки: все созвездия видимы (кроме id 20) не позже 1 января 3304 — `MAPBUILDER`.
//! - Звёздные карты партии: общие — купленный сектор открыт всем; личные —
//!   только купившему ([`World::sector_open_for`]): другим игрокам правительство продаёт его заново, на их карте он
//!   закрыт, цели их заданий в нём не выбираются. Мир (новости, события рынка, стройки) считает по «открыто хоть кем-то».

use crate::cmd::Reject;
use crate::model::*;
use crate::money::Size;
use crate::news::si;

/// Скрытое созвездие (не продаётся).
pub(crate) const HIDDEN_SECTOR: u32 = 20;
/// Сутки 1 января 3304 (сутки 301 — 1 января 3300, годы 3300…3303 не високосные).
const FIRST_DAY: u32 = 301;
/// Точность совпадения концов отрезков контура.
const EPS: f32 = 0.1;

/// Тексты карты по порядку [`World::map_picks`]: ключ `Lang.dat` и сдвиг офсета.
pub const MAP_TEXTS: [(&str, i32); 3] = [
    ("FormGov.BuyMap.GovAsk", 0),
    ("FormGov.BuyMap.GovAfterOk", 711),
    ("FormGov.BuyMap.GovAfterNo", 112),
];

/// Предложение карты: созвездие (id и место в списке созвездий) и цена.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapOffer {
    pub constellation: u32,
    pub place: usize,
    pub price: i64,
}

/// Есть ли у контуров `a` и `b` общий отрезок (концы совпадают в любом направлении).
fn shares_edge(a: &[[f32; 4]], b: &[[f32; 4]]) -> bool {
    let near = |x: f32, y: f32, u: f32, v: f32| (x - u).abs() < EPS && (y - v).abs() < EPS;
    a.iter().any(|p| {
        b.iter().any(|q| {
            (near(p[0], p[1], q[0], q[1]) && near(p[2], p[3], q[2], q[3]))
                || (near(p[0], p[1], q[2], q[3]) && near(p[2], p[3], q[0], q[1]))
        })
    })
}

impl World {
    /// Есть ли ответ «Есть ли для меня специальное задание?»: звезда планеты не в созвездии 20, или
    /// планета коалиции (владелец 0…4) и не главная пиратская.
    pub fn quest_answer(&self, pid: PlanetId) -> bool {
        let Some(p) = self.planets.get(&pid) else {
            return true;
        };
        let hidden = self
            .stars
            .get(&p.star)
            .is_some_and(|st| st.ai.constellation == HIDDEN_SECTOR);
        !hidden || ((0..=4).contains(&p.owner) && !p.ai.main_pirate)
    }

    /// Созвездие `id` открыто на карте корабля `sid`: при общих картах и без корабля — `visible`; при
    /// личных — ещё и не куплено другими игроками без него (сектора из [`World::sector_buyers`]); для корабля ИИ — как
    /// для мира.
    pub fn sector_open_for(&self, sid: Option<ShipId>, id: u32) -> bool {
        self.ai
            .constellations
            .iter()
            .find(|c| c.id == id)
            .is_some_and(|c| self.constellation_open_for(sid, c))
    }

    /// То же для найденного созвездия.
    pub fn constellation_open_for(
        &self,
        sid: Option<ShipId>,
        c: &crate::aidata::Constellation,
    ) -> bool {
        c.visible
            && (!self.private_maps
                || sid.is_none_or(|s| {
                    self.sector_buyers.get(&c.id).is_none_or(|b| {
                        b.contains(&s)
                            || !self.ships.get(&s).is_some_and(|x| self.is_player_ship(x))
                    })
                }))
    }

    /// Звёздные карты партии: общие или личные. При создании и загрузке партии; купленное раньше
    /// остаётся у купивших.
    pub fn set_private_maps(&mut self, private: bool) {
        self.private_maps = private;
    }

    /// Скрипт открыл или закрыл созвездие (`SectorVisible`): для всех, личная покупка забывается.
    pub(crate) fn sector_set_all(&mut self, id: u32) {
        self.sector_buyers.remove(&id);
    }

    /// Что правительство планеты `pid` предлагает игроку `sid` по «купить карту»; `None` — ответа нет.
    pub fn map_offer(&self, sid: ShipId, pid: PlanetId) -> Option<MapOffer> {
        let s = self.ships.get(&sid)?;
        let p = self.planets.get(&pid)?;
        let mine = self.stars.get(&s.star)?.ai.constellation;
        let cs = &self.ai.constellations;
        let my_edges = cs
            .iter()
            .find(|c| c.id == mine)
            .map_or(&[][..], |c| &c.edges[..]);
        let (place, c) = cs.iter().enumerate().find(|(_, c)| {
            !self.constellation_open_for(Some(sid), c)
                && c.id != HIDDEN_SECTOR
                && (c.id == mine || shares_edge(my_edges, &c.edges))
        })?;
        let owner = u8::try_from(p.owner.clamp(0, 7)).unwrap_or(7);
        // Богатство последнего пересчёта, а не сглаженное для покупок ИИ: то у игрока не меняется.
        let b = i64::from(self.ship_measures(s).wealth.max(0));
        let big = self.galaxy_money(Size::Big, owner);
        let price = ((b / self.rules.balance.authority.wealth).min(big)
            + self.rules.balance.authority.extra)
            / 10
            * 10;
        Some(MapOffer {
            constellation: c.id,
            place,
            price,
        })
    }

    /// Номера вариантов текстов карты (порядок [`MAP_TEXTS`]) у планеты `pid` сегодня.
    pub fn map_picks(&self, pid: PlanetId) -> [u32; 3] {
        let n = self.day as i32;
        let zp = self.planets.get(&pid).map_or(0, |p| p.seed);
        MAP_TEXTS.map(|(key, c)| {
            let off = (n / 10).wrapping_mul(zp).wrapping_add(c);
            let z = (n.wrapping_add(off) / 10) as u32;
            let count = (0..10)
                .take_while(|&i| {
                    let k = if i == 0 {
                        key.to_string()
                    } else {
                        format!("{key}{i}")
                    };
                    self.lines_opt(&k).is_some()
                })
                .count() as i32;
            si(0, count - 1, z).max(0) as u32
        })
    }

    /// Открыть скрытое у корабля `sid` созвездие с местом `place` в списке: общие карты — всем; личные —
    /// ему, первый открывший открывает сектор и миру.
    pub(crate) fn open_sector(&mut self, sid: ShipId, place: usize) {
        let private = self.private_maps;
        if let Some(c) = self.ai.constellations.get_mut(place) {
            if private {
                let buyers = self.sector_buyers.entry(c.id).or_default();
                if !c.visible {
                    buyers.clear();
                }
                buyers.insert(sid);
            } else {
                self.sector_buyers.remove(&c.id);
            }
            c.visible = true;
        }
    }

    /// «Да» карты: цена заново; денег меньше — отказ; деньги −`Ц`, созвездие видимо. `shown` — место и цена из
    /// вопроса игроку: сектор успел открыть напарник или цена другая — отказ, а не другая покупка.
    pub(crate) fn gov_buy_map(
        &mut self,
        sid: ShipId,
        pid: PlanetId,
        shown: (usize, i64),
    ) -> Result<(), Reject> {
        let o = (self.map_offer(sid, pid))
            .filter(|o| (o.place, o.price) == shown)
            .ok_or(Reject::OfferChanged)?;
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        if i64::from(s.ai.money) < o.price {
            return Err(Reject::NoMoney);
        }
        s.ai.money -= o.price as u32;
        self.open_sector(sid, o.place);
        if self.day <= FIRST_DAY + self.rules.balance.authority.years * 365
            && self
                .ai
                .constellations
                .iter()
                .all(|c| self.constellation_open_for(Some(sid), c) || c.id == HIDDEN_SECTOR)
        {
            self.ach_once(sid, "MAPBUILDER");
        }
        Ok(())
    }
}
