//! Ремонт на станциях: что чинит станция, множители цены по виду станции, скидка
//! пиратской базы по пиратской карьере; пиратская активность +4 за ремонт у пиратов.
//!
//! Лицензия: кроме пиратской и научной базы — станция с особым ключом названия
//! типа, содержащим `_licensed` (множитель артефактов 1). Уровень доминаторского предмета для починки —
//! [`repair_tech_level`]: у орудия наибольший из уровня предмета и уровня по таблице орудий.

use super::StationTalk;
use super::menu::Sec;
use crate::ai::buy::{hull_repair_price_with, repair_price_with};
use crate::custom_weapons::CustomWeapon;
use crate::model::*;
use crate::planetcmd::needs_repair_with;
use crate::speed::HULL;

/// Предмет, который починит станция: артефакт ли, номер в своём списке, цена с множителем станции, цена без
/// множителя у орудий «за узлы» (для узлов).
struct Fix {
    art: bool,
    idx: usize,
    price: i64,
    node_base: i64,
}

/// Цена ремонта станцией: снаряжение, артефакты, узлы.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RepairCost {
    pub eq: i64,
    pub art: i64,
    pub nodes: i64,
}

fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

fn tech_level_with(it: &GearItem, levels: &[u8; 18], custom: &[CustomWeapon]) -> i32 {
    let own = i32::from(it.tech);
    match it.kind {
        50..=67 => own.max(i32::from(levels[usize::from(it.kind - 50)])),
        _ => crate::custom_weapons::of(custom, it).map_or(own, |c| own.max(c.tech.into())),
    }
}

pub(crate) fn repair_tech_with(
    balance: &crate::balance::Balance,
    custom: &[CustomWeapon],
    it: &GearItem,
    know: i32,
) -> bool {
    let level = || tech_level_with(it, &balance.economy.weapon_level, custom);
    it.owner != 5 || know >= level() - balance.stock.repair
}

impl World {
    /// [`repair_tech_with`] по правилам и своим орудиям мира.
    pub(crate) fn repair_tech(&self, it: &GearItem, know: i32) -> bool {
        repair_tech_with(&self.rules.balance, &self.ai.custom_weapons, it, know)
    }

    /// Знание техники корабля `who` позволяет чинить предмет на экране корабля: корпус и не
    /// доминаторское — всегда, прочее — [`World::repair_tech`]. У транклюкатора — знание хозяина; правило партии
    /// «знание техники без ограничений» (байт 21) снимает проверку.
    pub fn repair_known(&self, who: &Ship, it: &GearItem) -> bool {
        if it.kind == HULL || self.rule_on(21) {
            return true;
        }
        let source = (who.ai.drone.as_ref())
            .and_then(|d| self.ships.get(&d.master))
            .unwrap_or(who);
        self.repair_tech(it, i32::from(source.gear.tech_knowledge))
    }

    /// Множители цены ремонта (снаряжение, артефакты) по виду станции: военная база — по званию игрока
    /// `remap(0 → 0,9, 7 → 0,2)`, артефакты не чинит; пиратская — 0,84 и 0,84; научная — 1 и 0,84; прочие — 1, артефакты
    /// не чинят (множитель 0 — «не чинит»).
    fn repair_mult(&self, s: &Ship, st: ShipId) -> (f64, f64) {
        let licensed = self
            .ships
            .get(&st)
            .is_some_and(|x| x.ai.type_key.contains("_licensed"));
        match self.station_kind(st) {
            "WB" => (
                self.rules.balance.repair.military
                    - self.rules.balance.repair.rank_discount * f64::from(s.ai.rank.min(7)),
                if licensed { 1.0 } else { 0.0 },
            ),
            "PB" => (
                self.rules.balance.repair.pirate,
                self.rules.balance.repair.pirate,
            ),
            "SB" => (1.0, self.rules.balance.repair.science),
            _ => (1.0, if licensed { 1.0 } else { 0.0 }),
        }
    }

    /// Что чинит станция `st` у корабля `s`: корпус всегда; прочее снаряжение — надетое и годное < 90 %, кроме
    /// орудий «за узлы» там, где артефакты не чинят; доминаторское — при знании техники станции ≥ уровень − 2;
    /// артефакты (надетые, < 90 %) — только у пиратской и научной базы и станций с `_licensed`.
    fn repair_plan(&self, s: &Ship, st: ShipId) -> Vec<Fix> {
        let (me, ma) = self.repair_mult(s, st);
        let arts = ma > 0.0;
        let know = self
            .ships
            .get(&st)
            .map_or(0, |x| i32::from(x.gear.tech_knowledge));
        let unrestricted = self.rule_on(21);
        let tech_ok = |it: &GearItem| unrestricted || it.kind == HULL || self.repair_tech(it, know);
        let mut out = Vec::new();
        for (idx, it) in s.gear.equipment.iter().enumerate() {
            let node = self.node_weapon(it);
            let base = if it.kind == HULL {
                hull_repair_price_with(&self.rules.balance.factors, it)
            } else if it.installed
                && (43..=68).contains(&it.kind)
                && needs_repair_with(&self.rules.balance.stores, it)
                && (arts || !node)
            {
                repair_price_with(&self.rules.balance.factors, it)
            } else {
                0
            };
            if base > 0 && tech_ok(it) {
                out.push(Fix {
                    art: false,
                    idx,
                    price: rnd(base as f64 * me),
                    node_base: if node { base } else { 0 },
                });
            }
        }
        if arts {
            for (idx, it) in s.gear.artifacts.iter().enumerate() {
                if it.installed && needs_repair_with(&self.rules.balance.stores, it) && tech_ok(it)
                {
                    let base = repair_price_with(&self.rules.balance.factors, it);
                    if base > 0 {
                        out.push(Fix {
                            art: true,
                            idx,
                            price: rnd(base as f64 * ma),
                            node_base: 0,
                        });
                    }
                }
            }
        }
        out
    }

    /// Цена ремонта станцией: суммы снаряжения и артефактов (каждый предмет — `Round(цена · множитель)`)
    /// и узлы за орудия «за узлы» — `max(1, round(Σ их ремонта · 0,0025))`.
    pub fn station_repair_cost(&self, sid: ShipId, st: ShipId) -> RepairCost {
        let Some(s) = self.ships.get(&sid) else {
            return RepairCost::default();
        };
        let plan = self.repair_plan(s, st);
        let sum = |art: bool| plan.iter().filter(|f| f.art == art).map(|f| f.price).sum();
        let node_sum: i64 = plan.iter().map(|f| f.node_base).sum();
        let nodes = if node_sum > 0 {
            ((node_sum as f64 * self.rules.balance.factors.workshop.nodes).round_ties_even() as i64)
                .max(1)
        } else {
            0
        };
        RepairCost {
            eq: sum(false),
            art: sum(true),
            nodes,
        }
    }

    /// Скидка пиратской базы, проценты: `Round(пиратская карьера / 1,3) + 1`.
    pub(super) fn pirate_discount(&self, s: &Ship) -> i64 {
        rnd(f64::from(s.ai.career[1]) / self.rules.balance.station_service.discount) + 1
    }

    /// Сколько снимает скидка `pct` % с цены `price`: `Round(f32(f32(Ц /
    /// 100) · Р))`.
    pub(crate) fn pirate_cut(price: i64, pct: i64) -> i64 {
        let r = |x: f64| f64::from(x as f32);
        rnd(r(r(price as f64 / 100.0) * pct as f64))
    }

    /// Ремонт на станции: `RepairAsk` → `RepairCost` → `RepairYes` / `RepairNo`; у пиратской базы цена
    /// со скидкой сразу на `RepairAsk` (`PBYouNeedRepair` / `PBYouNotNeedRepair`).
    pub(super) fn repair_step(&mut self, sid: ShipId, st: ShipId, sec: Sec) -> StationTalk {
        let kind = self.station_kind(st);
        let pb = kind == "PB";
        let key = |k: &str| format!("FormRuins.{kind}.Repair.{k}");
        let cont = self.lines("FormRuins.I_Continue");
        let Some(s) = self.ships.get(&sid).cloned() else {
            return StationTalk {
                station: st,
                ..StationTalk::default()
            };
        };
        let c = self.station_repair_cost(sid, st);
        let total = c.eq + c.art;
        let pct = if pb { self.pirate_discount(&s) } else { 0 };
        let pay = if pb {
            (total - Self::pirate_cut(total, pct)).max(1)
        } else {
            total
        };
        let menu = |w: &World| w.section_line(0, &cont, Some(Sec::Menu));
        let offer = |w: &World, t: String| {
            let t = if c.nodes > 0 {
                // Вплотную: пустую строку даёт `<ll>` в начале самого ключа.
                format!("{t}{}", w.lines(&key(&format!("{kind}CostAnswerNeedNode"))))
            } else {
                t
            };
            let can = pay <= i64::from(s.ai.money) && c.nodes <= w.service_nodes(sid, (1, st));
            // «Да» — только если денег и узлов хватает, иначе строки нет; «нет» — всегда.
            let mut answers = Vec::new();
            if can {
                answers.push(w.section_line(0, &w.lines(&key("PlayerOk")), Some(Sec::RepairYes)));
            }
            let no = w.lines(&key("PlayerNo"));
            answers.push(w.section_line(answers.len() as u32, &no, Some(Sec::RepairNo)));
            (t, answers)
        };
        let none = total == 0 && c.nodes == 0;
        let (text, answers) = match sec {
            Sec::RepairAsk if pb && none => {
                (self.lines(&key("PBYouNotNeedRepair")), vec![menu(self)])
            }
            Sec::RepairAsk if pb => offer(self, self.lines(&key("PBYouNeedRepair"))),
            // Первый шаг — один ответ «сколько стоит?».
            Sec::RepairAsk => (
                self.lines(&key(&format!("{kind}Answer"))),
                vec![self.section_line(
                    0,
                    &self.lines(&key("PlayerCostAsk")),
                    Some(Sec::RepairCost),
                )],
            ),
            Sec::RepairCost if none => (
                self.lines(&key(&format!("{kind}CostAnswerNonEquipmentsForRepair"))),
                vec![menu(self)],
            ),
            Sec::RepairCost => {
                let which = if total
                    < i64::from(self.ship_measures(&s).wealth)
                        / self.rules.balance.station_service.threshold
                {
                    "Good"
                } else {
                    "Bad"
                };
                offer(
                    self,
                    self.lines(&key(&format!("{kind}CostAnswerYouHave{which}Equipments"))),
                )
            }
            Sec::RepairYes => {
                if self.station_repair(sid, st, pay, c.nodes) {
                    self.refresh(sid);
                    if pb && let Some(s) = self.ships.get_mut(&sid) {
                        crate::rank::add_activity(
                            s,
                            crate::rank::PIRATE,
                            self.rules.balance.station_service.activity,
                        );
                    }
                    // `Sound.Repair` — на всех трёх станциях.
                    self.station_sound(sid, "Sound.Repair");
                } else {
                    return self.repair_step(
                        sid,
                        st,
                        if pb { Sec::RepairAsk } else { Sec::RepairCost },
                    );
                }
                (
                    self.lines(&key(&format!("{kind}AfterOk"))),
                    vec![menu(self)],
                )
            }
            _ => (
                self.lines(&key(&format!("{kind}AfterNo"))),
                vec![menu(self)],
            ),
        };
        self.repair_talk(sid, st, c, [pct, pay], &text, answers)
    }

    /// Реплика ремонта с подстановками: `<EqMoney>`, `<ArtMoney>`, `<Money>` / `<MoneyAll>` — сумма, `<MoneyDec>` — к
    /// оплате, `<Percent>` — скидка, `<NeedNode>` — узлы.
    fn repair_talk(
        &self,
        sid: ShipId,
        st: ShipId,
        c: RepairCost,
        [pct, pay]: [i64; 2],
        text: &str,
        answers: Vec<super::TalkLine>,
    ) -> StationTalk {
        let total = c.eq + c.art;
        let fill = |t: &str| {
            self.fill(sid, st, t)
                .replace("<EqMoney>", &crate::talk::yellow(&c.eq.to_string()))
                .replace("<ArtMoney>", &crate::talk::yellow(&c.art.to_string()))
                .replace("<MoneyAll>", &crate::talk::yellow(&total.to_string()))
                .replace("<MoneyDec>", &crate::talk::yellow(&pay.to_string()))
                .replace("<Percent>", &crate::talk::yellow(&pct.to_string()))
                .replace("<Money>", &crate::talk::yellow(&total.to_string()))
                .replace("<NeedNode>", &crate::talk::yellow(&c.nodes.to_string()))
        };
        StationTalk {
            station: st,
            text: fill(text),
            answers: answers
                .into_iter()
                .map(|mut l| {
                    l.text = fill(&l.text);
                    l
                })
                .collect(),
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        }
    }

    /// Ремонт станцией: деньги − `pay`, узлы − нужные (протоплазма трюма и склада у станции), починено то, что чинит станция (корпус цел, состояние
    /// 100, «сломан» снят). `false` — денег или узлов не хватает.
    fn station_repair(&mut self, sid: ShipId, st: ShipId, pay: i64, nodes: i64) -> bool {
        let Some(s) = self.ships.get(&sid) else {
            return false;
        };
        if pay > i64::from(s.ai.money) || nodes > self.service_nodes(sid, (1, st)) {
            return false;
        }
        let plan = self.repair_plan(s, st);
        let Some(s) = self.ships.get_mut(&sid) else {
            return false;
        };
        s.ai.money = (i64::from(s.ai.money) - pay).max(0) as u32;
        for f in plan {
            let it = if f.art {
                &mut s.gear.artifacts[f.idx]
            } else {
                &mut s.gear.equipment[f.idx]
            };
            if it.kind == HULL {
                it.hp = it.size;
            } else {
                it.condition = 100.0;
                it.broken = false;
            }
        }
        // Узлы — после починки: списание убирает стопки протоплазмы и сдвигает номера предметов плана.
        self.spend_service_nodes(sid, (1, st), nodes);
        true
    }
}
