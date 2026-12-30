//! Взятка правительству планеты.
//!
//! - Ответ «взятка» есть при видимом отношении планеты к игроку ≤ 59 (уровень «нормально») и планете не главной
//!   пиратской. У пиратской (владелец 7) цены нет — текст `GotoPB`, мир не меняется.
//! - Цена `Ц = Round((1 + 0,04·(100 − О)) · (К div 100) · Ф)`: `О` — видимое отношение, `К` — средний капитал
//!   рейнджеров, `Ф` — множитель владельца 0…4; каждое действие округляется до 24 бит.
//! - Оплата: деньги −`Ц`; отношение этой планеты +100, затем всех планет коалиции звезды игрока +20 по порядку планет
//!   звезды — обычным правилом `World::player_relation_add`. Тяга
//!   `R(101)` правила — системного генератора Delphi, не ГПСЧ галактики: миру не нужна.
//! - Варианты текстов — `Si[0, n − 1]((N + офсет) div 10)`; номера считает сервер для клиента
//!   ([`World::bribe_picks`]), тексты и звук `Sound.Sell` — клиент.
//! - Отношение планеты к игроку стало «враждебно» (< 10) — проверка `HATER`.

use crate::cmd::Reject;

use crate::model::*;
use crate::news::si;
use crate::path::r24;
use crate::speed::round_even;

/// Наибольшее видимое отношение, при котором есть ответ «взятка».
pub const BRIBE_MAX_RELATION: i32 = 59;

/// Тексты взятки по порядку [`World::bribe_picks`]: ключ `Lang.dat`, делитель дня, сдвиг.
pub const BRIBE_TEXTS: [(&str, i32, i32); 7] = [
    ("FormGov.Bribe.I_Bribe", 10, 239_516),
    ("FormGov.Bribe.Question", 10, 223_429),
    ("FormGov.Bribe.Ok", 5, 8_168_236),
    ("FormGov.Bribe.No", 5, 23_985),
    ("FormGov.Bribe.QuestionOk", 5, 7_156_317),
    ("FormGov.Bribe.QuestionNo", 5, 92_874_253),
    ("FormGov.Bribe.GotoPB", 10, 112),
];

/// Предложение взятки: пиратская планета (`GotoPB`, без цены) или цена.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BribeOffer {
    Pirate,
    Price(i64),
}

impl World {
    /// Что правительство планеты `pid` отвечает игроку `sid` на «взятку»; `None` — ответа нет.
    pub fn bribe_offer(&self, sid: ShipId, pid: PlanetId) -> Option<BribeOffer> {
        let p = self.planets.get(&pid)?;
        if p.ai.main_pirate {
            return None;
        }
        let o = self.planet_relation_to(pid, sid)?;
        if o > self.rules.balance.authority.bribe {
            return None;
        }
        match p.owner {
            7 => Some(BribeOffer::Pirate),
            0..=4 => {
                let rates = &self.rules.balance.authority;
                // `f32((100 − О)/100)`, `f32(· 4)`, `f32(+ 1)`, `f32(· (К div 100))`, `f32(· Ф)`: «4» — шаг цены на 100.
                let x = r24(f64::from(100 - o) / 100.0);
                let r = r24(r24(x * r24(rates.step * 100.0)) + 1.0).clamp(1.0, rates.cap);
                let k = f64::from(self.ai.avg_capital / rates.capital);
                let f = r24(self.rules.balance.economy.owner_price[p.owner as usize]);
                Some(BribeOffer::Price(round_even(r24(r24(r * k) * f)) as i64))
            }
            _ => None,
        }
    }

    /// Номера вариантов текстов взятки (порядок [`BRIBE_TEXTS`]) у планеты `pid` сегодня: офсет `(N div d)·ЗП + c`,
    /// вариант `Si[0, n − 1]((N + офсет) div 10)`, 32 бита со знаком.
    pub fn bribe_picks(&self, pid: PlanetId) -> [u32; 7] {
        let n = self.day as i32;
        let zp = self.planets.get(&pid).map_or(0, |p| p.seed);
        BRIBE_TEXTS.map(|(key, d, c)| {
            let off = (n / d).wrapping_mul(zp).wrapping_add(c);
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

    /// Оплата взятки: цена заново; денег меньше — отказ; деньги −`Ц`, этой планете +100, затем планетам
    /// коалиции звезды +20 по порядку планет звезды.
    pub(crate) fn gov_bribe(&mut self, sid: ShipId, pid: PlanetId) -> Result<(), Reject> {
        let Some(BribeOffer::Price(c)) = self.bribe_offer(sid, pid) else {
            return Err(Reject::NotNeeded);
        };
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        if i64::from(s.ai.money) < c {
            return Err(Reject::NoMoney);
        }
        s.ai.money -= c as u32;
        self.player_relation_add(pid, sid, self.rules.balance.authority.home);
        let star = self.planets.get(&pid).map_or(0, |p| p.star);
        let list = self
            .stars
            .get(&star)
            .map_or_else(Vec::new, |st| st.planets.clone());
        for q in list {
            if matches!(self.planets.get(&q).map(|p| p.owner), Some(0..=4)) {
                self.player_relation_add(q, sid, self.rules.balance.authority.neighbour);
            }
        }
        Ok(())
    }

    /// Обычное изменение отношения планеты `pid` к игроку `sid` на `Δ`: при `Δ > 0` и обаянии
    /// `о > 0` — `Δ += Round(о · Δ · 0,2)`; хранимое `+= Δ` с зажимом 0…100. Тяги генератора галактики нет.
    pub(crate) fn player_relation_add(&mut self, pid: PlanetId, sid: ShipId, mut delta: i32) {
        if delta > 0
            && let Some(s) = self.ships.get(&sid)
        {
            let charm = crate::ai::buy::skill_of(self, s, 4);
            if charm > 0 {
                delta += round_even(
                    f64::from(charm) * f64::from(delta) * self.rules.balance.authority.charm,
                ) as i32;
            }
        }
        if let Some(i) = self.ai.ranger_ids.iter().position(|r| *r == sid)
            && let Some(r) = self
                .planets
                .get_mut(&pid)
                .and_then(|p| p.ai.relations.get_mut(i))
        {
            *r = (i32::from(*r) + delta).clamp(0, 100) as u8;
        }
        if self
            .planet_relation_to(pid, sid)
            .is_some_and(|r| r < self.rules.balance.authority.hostile)
        {
            self.ach_hater(sid);
        }
    }
}
