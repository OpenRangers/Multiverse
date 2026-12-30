//! Модули за узлы в центре рейнджеров: «получить новый микромодуль» (`TakeNod`) —
//! три предложения (большой, средний, малый) с ценой в узлах нод-счёта; «сдать микромодули» (`GiveNod`) — модули из
//! трюма за узлы.
//!
//! Предложения не хранятся: в одни сутки у одной станции и игрока они считаются одинаково (зёрна — номер суток, свои
//! числа, номер попытки, id станции), без тяг генератора.
//!
//! «Общий выбор микромодуля» — [`crate::shopdata::pick_module_by`]; предмет-модуль в трюме — вид 71 весом 1; «нужен
//! игроку» — есть предмет снаряжения без модуля, надетый или в трюме, куда он ставится (`fits`), и такого же модуля в
//! трюме нет.

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::model::*;
use crate::shopdata::pick_module_by_with;

/// Уровни предложения: (свои числа — обычные сутки, «редкие» сутки большого), окно приоритетов, ключ текста.
pub(crate) const LEVELS: [(&str, i32, i32); 3] =
    [("Big", 10, 30), ("Average", 31, 69), ("Small", 70, 100)];
const OWN: [i64; 3] = [32_465_621, 2_351_417, 0];
const OWN_RARE_BIG: i64 = 2_938_629;

/// Предложение: место шаблона в таблице модулей и цена в узлах.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodOffer {
    pub pos: usize,
    pub price: i64,
}

/// `Si[a, b](z)` — разовое целое без сдвига ГПСЧ.
fn si(a: i64, b: i64, z: i64) -> i64 {
    z.rem_euclid((b - a + 1).max(1)) + a
}

fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// `Ц / 1,5` по приоритету шаблона: `б = Round(remap(приоритет; 0 → 2000, 100 → 100))`,
/// `Ц = Si[Round(0,8 · б), Round(1,2 · б)](б + id станции)`.
fn base_price(cfg: &crate::balance::NodesDeal, priority: i32, st: ShipId) -> f64 {
    let b = rnd(cfg.base - cfg.priority * f64::from(priority)).max(0);
    let c = si(
        rnd(cfg.spread_min * b as f64),
        rnd(cfg.spread_max * b as f64),
        b + i64::from(st),
    );
    c as f64 / cfg.div
}

/// Цена уровня `level` (0 большой, 1 средний, 2 малый) по приоритету; `prev` — цена предыдущего уровня.
fn level_price(
    cfg: &crate::balance::NodesDeal,
    level: usize,
    priority: i32,
    st: ShipId,
    prev: Option<i64>,
) -> i64 {
    let c = base_price(cfg, priority, st);
    let capped = |p: Option<i64>| p.map_or(c, |p| c.min((p / cfg.previous) as f64));
    match level {
        0 => rnd(c) / 100 * 100,
        1 => rnd(capped(prev)) / 100 * 100,
        _ => rnd(capped(prev)) / 10 * 10,
    }
}

impl World {
    /// Шаблон с расовым ограничением годен у станции `st`: среди его
    /// владельцев есть хозяин станции по положению ([`crate::ai::ranger::station_owners`]).
    pub(crate) fn station_module_ok(&self, st: ShipId, m: &crate::shopdata::MicroModule) -> bool {
        let Some(s) = self.ships.get(&st).filter(|_| m.racial) else {
            return true;
        };
        let control = self
            .stars
            .get(&s.star)
            .map_or(crate::ai::view::SIDE_COALITION, |x| x.ai.control[0]);
        crate::ai::ranger::station_owners(s.ai.standing, control)
            .is_none_or(|mut r| r.any(|o| m.owner_fits(o)))
    }

    /// Модуль `pos` нужен кораблю: есть предмет снаряжения без модуля (надетый или в трюме), куда он
    /// ставится ([`World::module_fitter`]: ещё и `BlockMM` особого модуля и акрин), и такого же модуля в трюме нет.
    fn module_needed(&self, s: &Ship, pos: usize) -> bool {
        let index = pos as i32 + 1;
        let in_cargo = s
            .gear
            .equipment
            .iter()
            .any(|i| i.kind == 71 && i.mm.is_some_and(|r| r.index == index));
        // «Только особый» игроку не нужен никогда.
        let special = (self.rules.shop.modules.get(pos)).is_some_and(|m| m.special);
        !in_cargo && !special && s.gear.equipment.iter().any(|i| self.module_fitter(i)(pos))
    }

    /// Три предложения центра рейнджеров. `give` — пересчёт для `GiveNod` (номера попыток 2…51 у большого и
    /// среднего, 1…50 у малого); иначе `TakeNod` (2…52).
    pub fn nod_offers(&self, sid: ShipId, st: ShipId, give: bool) -> [Option<NodOffer>; 3] {
        let Some(s) = self.ships.get(&sid) else {
            return [None; 3];
        };
        let n = i64::from(self.day);
        let rare =
            (n + i64::from(s.ai.rng)).rem_euclid(self.rules.balance.nodes_deal.rare_cycle) == 0;
        let mods = &self.rules.shop.modules;
        let mut out = [None; 3];
        let mut prev = None;
        for (level, _) in LEVELS.iter().enumerate() {
            let (own, lo, hi) = match (level, rare) {
                (0, true) => (OWN_RARE_BIG, 0, self.rules.balance.nodes_deal.rare_top),
                _ => (
                    OWN[level],
                    self.rules.balance.services.node_low[level],
                    self.rules.balance.services.node_high[level],
                ),
            };
            let tries = match (give, level) {
                (false, _) => 2..=self.rules.balance.desk.trials + 2,
                (true, 2) => 1..=self.rules.balance.desk.trials,
                (true, _) => 2..=self.rules.balance.desk.trials + 1,
            };
            let found = tries.into_iter().find_map(|k: i64| {
                let seed = n / self.rules.balance.nodes_deal.refresh + own + 17 * k + i64::from(st);
                pick_module_by_with(&self.rules.balance.stock, mods, seed as u32, lo, hi, |m| {
                    self.station_module_ok(st, m)
                })
                .filter(|&p| self.module_needed(s, p))
            });
            out[level] = found.map(|pos| {
                let price = level_price(
                    &self.rules.balance.nodes_deal,
                    level,
                    mods[pos].priority,
                    st,
                    prev,
                );
                NodOffer { pos, price }
            });
            if let Some(o) = out[level] {
                prev = Some(o.price);
            }
        }
        out
    }

    /// Модуль за узлы одного уровня по попыткам: `kind` 2 — большой, 1 —
    /// средний, иной — малый; `k` — номер попытки, иначе первая из 0…50 с модулем, нужным игроку `sid`, а нужного нет
    /// — модуль попытки 50. `invert` — «редкость» суток наоборот. Итог — место шаблона в таблице модулей.
    pub(crate) fn nod_chain(
        &self,
        sid: Option<ShipId>,
        st: ShipId,
        kind: i64,
        k: Option<i64>,
        invert: bool,
    ) -> Option<usize> {
        let s = sid.and_then(|id| self.ships.get(&id));
        let n = i64::from(self.day);
        let rare = ((n + s.map_or(0, |s| i64::from(s.ai.rng)))
            .rem_euclid(self.rules.balance.nodes_deal.rare_cycle)
            == 0)
            != invert;
        let level = match kind {
            2 => 0,
            1 => 1,
            _ => 2,
        };
        let (own, lo, hi) = match (level, rare) {
            (0, true) => (OWN_RARE_BIG, 0, self.rules.balance.nodes_deal.rare_top),
            _ => (
                OWN[level],
                self.rules.balance.services.node_low[level],
                self.rules.balance.services.node_high[level],
            ),
        };
        let mods = &self.rules.shop.modules;
        let mut stock = self.rules.balance.stock.clone();
        if k.is_some() {
            stock.pick_width = 0;
        }
        let pick = |k: i64| {
            // В API попытки нумеруются с нуля. У TakeNod первая тяга
            // использует 17 · (0 + 2), как и явная попытка 0.
            let seed =
                n / self.rules.balance.nodes_deal.refresh + own + 17 * (k + 2) + i64::from(st);
            pick_module_by_with(&stock, mods, seed as u32, lo, hi, |m| {
                self.station_module_ok(st, m)
            })
        };
        match k {
            Some(k) => pick(k),
            None => (0..=self.rules.balance.desk.trials)
                .find_map(|k| pick(k).filter(|&p| s.is_some_and(|s| self.module_needed(s, p))))
                .or_else(|| pick(self.rules.balance.desk.trials)),
        }
    }

    /// Цена сдачи модуля шаблона `pos`: `max(5, Round(0,3 · ц))`, `ц` — цена его уровня по приоритету с ценами
    /// текущих предложений вместо цен большого и среднего.
    fn give_price(&self, offers: &[Option<NodOffer>; 3], pos: usize, st: ShipId) -> i64 {
        let p = self.rules.shop.modules.get(pos).map_or(50, |m| m.priority);
        let level = match p {
            x if x <= self.rules.balance.desk.priority_low => 0,
            x if x <= self.rules.balance.desk.priority_high => 1,
            _ => 2,
        };
        let prev = (level > 0)
            .then(|| offers[level - 1].map(|o| o.price))
            .flatten();
        rnd(self.rules.balance.nodes_deal.return_share
            * level_price(&self.rules.balance.nodes_deal, level, p, st, prev) as f64)
        .max(self.rules.balance.nodes_deal.return_floor)
    }

    /// Шаги разделов модулей за узлы; `None` — не отсюда.
    pub(super) fn nodes_step(&mut self, sid: ShipId, st: ShipId, sec: &Sec) -> Option<StationTalk> {
        let pre = "FormRuins.RC.";
        let cont = self.lines("FormRuins.I_Continue");
        let base = self
            .ships
            .get(&sid)
            .map_or(0, |s| i64::from(s.ai.base_nodes));
        let (text, answers) = match sec {
            Sec::TakeNod => self.take_nod_view(sid, st, base),
            Sec::TakeNodYes(level) => {
                let offer = self.nod_offers(sid, st, false)[*level];
                let o = offer.filter(|o| o.price <= base)?;
                let m = self.rules.shop.modules[o.pos].clone();
                // Предмет — как у модуля-награды: цена по шаблону, владелец 6.
                let it = self.module_item(o.pos, 6);
                self.ai.events.push(crate::aidata::GalaxyEvent {
                    texts: Vec::new(),
                    kind: "PlayerReceivesMM".into(),
                    day: self.day as i32,
                    data: vec![it.id as i32, o.pos as i32, o.price as i32],
                });
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.base_nodes -= o.price as i32;
                    s.gear.equipment.push(it);
                }
                // Модуль за узлы со счёта показателей не пересчитывает.
                self.keep_measures = true;
                self.station_sound(sid, "Sound.Sell");
                let t = self
                    .lines(&format!("{pre}TakeNod.RCAfterPlayerOk"))
                    .replace("<NodCnt>", &super::number(o.price))
                    .replace("<Name>", &super::yellow(&m.name));
                (t, vec![self.section_line(0, &cont, Some(Sec::Menu))])
            }
            Sec::TakeNodNo => (
                self.lines(&format!("{pre}TakeNod.RCAfterPlayerNo")),
                vec![self.section_line(0, &cont, Some(Sec::Menu))],
            ),
            Sec::GiveNod => self.give_nod_view(sid, st),
            Sec::GiveNodYes(item) => {
                let offers = self.nod_offers(sid, st, true);
                let found = self.ships.get(&sid).and_then(|s| {
                    s.gear
                        .equipment
                        .iter()
                        .find(|i| i.id == *item && i.kind == 71)
                        .cloned()
                });
                let it = found?;
                let pos = it.mm.map_or(0, |r| (r.index - 1).max(0) as usize);
                let price = self.give_price(&offers, pos, st);
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.gear.equipment.retain(|i| i.id != *item);
                    s.ai.base_nodes += price as i32;
                }
                self.ach_nodes(sid);
                self.station_sound(sid, "Sound.Sell");
                // `GiveNod.AfterOk` на экране не виден: новый список сразу его заменяет.
                self.give_nod_view(sid, st)
            }
            Sec::GiveNodNo => (
                self.lines(&format!("{pre}GiveNod.AfterNo")),
                vec![self.section_line(0, &cont, Some(Sec::Menu))],
            ),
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

    /// `TakeNod`: `RCAnswer`, три предложения (`<Count>`, `<Name>`, `<Text>`), `RCAnswerEnd`; «беру» — серые при
    /// нехватке узлов на базе; «нет».
    fn take_nod_view(&self, sid: ShipId, st: ShipId, base: i64) -> (String, Vec<TalkLine>) {
        let pre = "FormRuins.RC.TakeNod.";
        let offers = self.nod_offers(sid, st, false);
        let mut text = vec![self.lines(&format!("{pre}RCAnswer"))];
        let mut answers = Vec::new();
        for (level, o) in offers.iter().enumerate() {
            let Some(o) = o else {
                continue;
            };
            let m = &self.rules.shop.modules[o.pos];
            // Описание — как в карточке модуля, с числами бонусов.
            let about = self.module_text(o.pos);
            let sub = |t: String| {
                t.replace("<Count>", &super::number(o.price))
                    .replace("<Name>", &super::yellow(&m.name))
                    .replace("<Text>", &about)
            };
            text.push(sub(self.lines(&format!("{pre}RCAnswer{}", LEVELS[level].0))));
            let ok = sub(self.lines(&format!("{pre}PlayerOk")));
            let act = (o.price <= base).then_some(Sec::TakeNodYes(level));
            answers.push(self.section_line(answers.len() as u32, &ok, act));
        }
        text.push(self.lines(&format!("{pre}RCAnswerEnd")));
        let no = self.lines(&format!("{pre}PlayerNo"));
        answers.push(self.section_line(answers.len() as u32, &no, Some(Sec::TakeNodNo)));
        (text.join("\n"), answers)
    }

    /// `GiveNod`: модули из трюма с ценой сдачи; «нет» и «сдать <модуль>» по каждому.
    fn give_nod_view(&self, sid: ShipId, st: ShipId) -> (String, Vec<TalkLine>) {
        let pre = "FormRuins.RC.GiveNod.";
        let offers = self.nod_offers(sid, st, true);
        let items: Vec<GearItem> = self.ships.get(&sid).map_or_else(Vec::new, |s| {
            s.gear
                .equipment
                .iter()
                .filter(|i| i.kind == 71)
                .cloned()
                .collect()
        });
        let mut text = vec![self.lines(&format!("{pre}Answer")), "-".repeat(28)];
        let no = self.lines(&format!("{pre}PlayerNo"));
        let mut answers = vec![self.section_line(0, &no, Some(Sec::GiveNodNo))];
        if items.is_empty() {
            text.push(self.lines(&format!("{pre}Nothing")));
        }
        for it in &items {
            let pos = it.mm.map_or(0, |r| (r.index - 1).max(0) as usize);
            let price = self.give_price(&offers, pos, st);
            let name = self
                .rules
                .shop
                .modules
                .get(pos)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            let sub = |t: String| {
                t.replace("<Name>", &super::yellow(&name))
                    .replace("<Count>", &super::number(price))
            };
            text.push(sub(self.lines(&format!("{pre}Nod"))));
            let ok = sub(self.lines(&format!("{pre}PlayerOk")));
            answers.push(self.section_line(
                answers.len() as u32,
                &ok,
                Some(Sec::GiveNodYes(it.id)),
            ));
        }
        if !items.is_empty() {
            text.push("-".repeat(28));
            text.push(self.lines(&format!("{pre}Sum")));
        }
        (text.join("\n"), answers)
    }
}
