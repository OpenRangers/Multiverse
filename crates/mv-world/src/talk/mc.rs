use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::ai::rng::ShipRng;
use crate::ai::view::{OWNER_PIRATES, SIDE_PIRATES};
use crate::health::{bio_artifacts, su};
use crate::model::*;
use crate::money::Size;

fn blue(s: &str) -> String {
    format!("<color=0,50,200>{s}</color>")
}

impl World {
    fn mc_pirate_star(&self, st: ShipId) -> bool {
        self.ships
            .get(&st)
            .and_then(|x| self.stars.get(&x.star))
            .is_some_and(|z| z.ai.control[0] == SIDE_PIRATES)
    }

    fn mc_owner(&self, st: ShipId) -> u8 {
        self.ships.get(&st).map_or(0, |x| x.owner.clamp(0, 7) as u8)
    }

    /// Медполис действует в этом медцентре: счётчик > 0 и звезда не пиратская.
    fn mc_policy(&self, sid: ShipId, st: ShipId) -> bool {
        self.ships
            .get(&sid)
            .is_some_and(|s| s.ai.policies[crate::aidata::POLICY_MED] > 0)
            && !self.mc_pirate_star(st)
    }

    /// Цена лечения болезни `k` без полиса: значение по уровню размера — уровень = класс, `[мини-деньги,
    /// средние деньги]` владельца станции, разброс 50 %, зерно `(N div 10) · ЗГ · k`.
    pub fn ill_price(&self, st: ShipId, k: usize) -> i64 {
        let owner = self.mc_owner(st);
        let lo = self.galaxy_money(Size::Mini, owner) as i32;
        let hi = self.galaxy_money(Size::Average, owner) as i32;
        let z = (self.day / self.rules.balance.clinic.period)
            .wrapping_mul(self.ai.seed as u32)
            .wrapping_mul(k as u32);
        i64::from(crate::probe::level_value(
            self.rules.balance.medicine.illnesses[k - 1].class,
            lo,
            hi,
            self.rules.balance.clinic.treatment,
            z,
        ))
    }

    /// Болезни 1…12 с прогрессом ≠ 0.
    fn mc_ills(s: &Ship) -> Vec<usize> {
        (1..=12)
            .filter(|&k| s.gear.health.get(k - 1).is_some_and(|p| *p != 0.0))
            .collect()
    }

    /// «Всё сразу»: сумма цен без полиса `div 3` + «малые деньги» владельца.
    fn mc_all_price(&self, st: ShipId, ills: &[usize]) -> i64 {
        let sum: i64 = ills.iter().map(|&k| self.ill_price(st, k)).sum();
        sum / self.rules.balance.clinic.package + self.galaxy_money(Size::Small, self.mc_owner(st))
    }

    /// Шаги медцентра; `None` — не отсюда.
    pub(super) fn mc_step(&mut self, sid: ShipId, st: ShipId, sec: &Sec) -> Option<StationTalk> {
        let ill = "FormRuins.MC.Illnes.";
        let stim = "FormRuins.MC.Stimulants.";
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let s = self.ships.get(&sid)?.clone();
        let pirate = s.owner == OWNER_PIRATES;
        let pstar = self.mc_pirate_star(st);
        let money = i64::from(s.ai.money);
        let (text, answers) = match sec {
            Sec::Exam => self.mc_exam(sid, st),
            Sec::ExamCure(k) => {
                let k = *k;
                let price = self.ill_price(st, k);
                let pay = if self.mc_policy(sid, st) {
                    price / self.rules.balance.clinic.policy
                } else {
                    price
                };
                if !(1..=12).contains(&k) || pay > money || !Self::mc_ills(&s).contains(&k) {
                    return None;
                }
                if k == 3 {
                    self.dom_look.remove(&sid);
                }
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.health.fill();
                    x.gear.health[k - 1] = 0.0;
                    x.ai.health.sources[k - 1].clear();
                    x.ai.money = (money - pay) as u32;
                    x.ai.health.immunity =
                        x.ai.health
                            .immunity
                            .saturating_add(self.rules.balance.clinic.single)
                            .min(100);
                }
                self.station_sound(sid, "Sound.Sell");
                let name = self.lines(&format!("Illness.Illness.{}.Name", k - 1));
                let key = if pstar {
                    "MCSeeAfterIllPirate"
                } else {
                    "MCSeeAfterIll"
                };
                let mut after = self
                    .lines(&format!("{ill}{key}"))
                    .replace("<IllName>", &blue(&name));
                let left = self.ships.get(&sid).map(Self::mc_ills).unwrap_or_default();
                if left.is_empty() && s.ai.health.radiation.0 != 0.0 {
                    after = format!(
                        "{after}\n{}",
                        self.lines(&format!("{ill}MCSeeAfterIllRadiation"))
                    );
                }
                // Заново — только ответы, описаний болезней больше нет; не осталось ничего — меню под этим же текстом.
                if left.is_empty() && s.ai.health.radiation.0 == 0.0 {
                    (after, menu(self))
                } else {
                    (after, self.mc_exam(sid, st).1)
                }
            }
            Sec::ExamCureAll => {
                let ills = Self::mc_ills(&s);
                let price = self.mc_all_price(st, &ills);
                if ills.is_empty() || price > money {
                    return None;
                }
                if ills.contains(&3) {
                    self.dom_look.remove(&sid);
                }
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.health.fill();
                    for &k in &ills {
                        x.gear.health[k - 1] = 0.0;
                        x.ai.health.sources[k - 1].clear();
                    }
                    x.ai.money = (money - price) as u32;
                    x.ai.health.immunity =
                        x.ai.health
                            .immunity
                            .saturating_add(self.rules.balance.clinic.all)
                            .min(100);
                }
                self.station_sound(sid, "Sound.Sell");
                let date = self.date_text(i64::from(self.day));
                let year = date.rsplit(' ').next().unwrap_or_default().to_string();
                let t = self
                    .lines(&format!("{ill}MCSeeAfterIllAll"))
                    .replace("<CurrentYear>", &blue(&year));
                (t, menu(self))
            }
            Sec::ExamNo => (self.lines(&format!("{ill}MCSeeAfterNo")), menu(self)),
            Sec::ExamExit => {
                let key = if pirate && pstar {
                    "MCSeeAfterExitPirate"
                } else {
                    "MCSeeAfterExit"
                };
                (self.lines(&format!("{ill}{key}")), menu(self))
            }
            Sec::Stims => self.mc_stims(sid, st),
            Sec::StimBuy(i) => {
                let i = *i;
                let rank = if pstar { s.ai.pirate_rank } else { s.ai.rank };
                let price = self.stim_price(sid, st, i);
                let active = s.gear.health.get(i - 1).is_some_and(|p| *p >= 100.0);
                if !self.stim_offer(rank).contains(&i) || active || price > money {
                    return None;
                }
                let n = self.day as i32;
                let end = n + self.stim_days(st, i);
                if let Some(x) = self.ships.get_mut(&sid) {
                    x.ai.health.fill();
                    if x.gear.health.len() < 24 {
                        x.gear.health.resize(24, 0.0);
                    }
                    x.gear.health[i - 1] = 100.0;
                    x.ai.health.sources[i - 1].clear();
                    let d = &mut x.ai.health.days[i - 1];
                    d[0] = n;
                    d[1] = end;
                    d[2] += 1;
                    x.ai.money = (money - price) as u32;
                    x.ai.health.immunity =
                        x.ai.health
                            .immunity
                            .saturating_sub(self.rules.balance.clinic.penalty);
                    x.ai.health.stims = x.ai.health.stims.saturating_add(1);
                }
                self.ach_health(sid, true);
                self.station_sound(sid, "Sound.Sell");
                let name = self.lines(&format!("Illness.Stimulant.{}.Name", i - 13));
                let t = self
                    .lines(&format!("{stim}MCAfterPlayerStim"))
                    .replace("<StimName>", &blue(&name))
                    .replace("<Date>", &blue(&self.date_text(i64::from(end))));
                (t, menu(self))
            }
            Sec::StimNo => {
                let key = if pstar {
                    "MCAfterPlayerNoPirate"
                } else {
                    "MCAfterPlayerNo"
                };
                (self.lines(&format!("{stim}{key}")), menu(self))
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

    /// Медобследование: `MCSee` (пирату `MCSeePirate`); болезни — `MCSeeIllness` со строками
    /// `MCSeeIll` (и `MCSeeRadiation`), ответы по болезням, «всё сразу», «нет»; только облучение — `MCSeeCureless` и
    /// «выйти»; здоров — `MCSeeGood<звезда>To<игрок>` и меню. Показ начинающейся болезни — её применений +1.
    fn mc_exam(&mut self, sid: ShipId, st: ShipId) -> (String, Vec<TalkLine>) {
        let pre = "FormRuins.MC.Illnes.";
        let Some(s) = self.ships.get(&sid).cloned() else {
            return (String::new(), Vec::new());
        };
        let pirate = s.owner == OWNER_PIRATES;
        let pstar = self.mc_pirate_star(st);
        let policy = self.mc_policy(sid, st);
        let money = i64::from(s.ai.money);
        let ills = Self::mc_ills(&s);
        let rad = s.ai.health.radiation.0 != 0.0;
        let mut text = self.lines(&format!(
            "{pre}{}",
            if pirate { "MCSeePirate" } else { "MCSee" }
        ));
        let mut answers = Vec::new();
        if ills.is_empty() && !rad {
            let key = format!(
                "{pre}MCSeeGood{}To{}",
                if pstar { "Pirate" } else { "Normal" },
                if pirate { "Pirate" } else { "Normal" }
            );
            text = format!("{text}\n{}", self.lines(&key));
            let cont = self.lines("FormRuins.I_Continue");
            answers.push(self.section_line(0, &cont, Some(Sec::Menu)));
            return (text, answers);
        }
        if let Some(x) = self.ships.get_mut(&sid) {
            x.ai.health.fill();
            for &k in &ills {
                if x.gear.health[k - 1] < 100.0 {
                    x.ai.health.days[k - 1][2] += 1;
                }
            }
        }
        self.ach_health(sid, false);
        let mut rows = Vec::new();
        for &k in &ills {
            let price = self.ill_price(st, k);
            let pay = if policy {
                price / self.rules.balance.clinic.policy
            } else {
                price
            };
            let name = self.lines(&format!("Illness.Illness.{}.Name", k - 1));
            let kind = if s.gear.health[k - 1] >= 100.0 {
                "MCSeeIllType1"
            } else {
                "MCSeeIllType2"
            };
            let d = s.ai.health.day(k);
            rows.push(
                self.lines(&format!("{pre}MCSeeIll"))
                    .replace("<IllName>", &blue(&name))
                    .replace("<MCSeeIllType>", &self.lines(&format!("{pre}{kind}")))
                    .replace("<Date>", &blue(&self.date_text(i64::from(d[0]))))
                    .replace("<InfectionObjectName>", &blue(s.ai.health.source(k)))
                    .replace("<Money>", &blue(&price.to_string())),
            );
            let label = self
                .lines(&format!("{pre}PlayerIll"))
                .replace("<IllName>", &name)
                .replace("<Money>", &crate::talk::yellow(&pay.to_string()));
            let act = (pay <= money).then_some(Sec::ExamCure(k));
            answers.push(self.section_line(answers.len() as u32, &label, act));
        }
        if rad {
            rows.push(self.lines(&format!("{pre}MCSeeRadiation")));
        }
        if ills.is_empty() {
            let t = self.lines(&format!("{pre}MCSeeCureless"));
            text = format!("{text}\n{}", t.replace("<MCSeeIll>", &rows.join("\n")));
            let key = if pirate {
                "PlayerExitPirate"
            } else {
                "PlayerExit"
            };
            let exit = self.lines(&format!("{pre}{key}"));
            answers.push(self.section_line(0, &exit, Some(Sec::ExamExit)));
            return (text, answers);
        }
        let all = self.mc_all_price(st, &ills);
        let key = if pstar {
            "MCSeeIllnessPirate"
        } else {
            "MCSeeIllness"
        };
        let t = self.lines(&format!("{pre}{key}"));
        text = format!("{text}\n{}", t.replace("<MCSeeIll>", &rows.join("\n")));
        let label = self
            .lines(&format!("{pre}PlayerIllAll"))
            .replace("<Money>", &crate::talk::yellow(&all.to_string()));
        let act = (all <= money).then_some(Sec::ExamCureAll);
        answers.push(self.section_line(answers.len() as u32, &label, act));
        let no = self.lines(&format!("{pre}PlayerNo"));
        answers.push(self.section_line(answers.len() as u32, &no, Some(Sec::ExamNo)));
        (text, answers)
    }

    /// Предложение стимуляторов: состояние `ЗГ · (N div 13)` шагает как ГПСЧ, вид `Si[13, 24](s)`
    /// берётся при `Su(s) ≤ шанс` (без повторов), всего `max(2, звание div 2 + 1) + 1`; по возрастанию.
    pub fn stim_offer(&self, rank: u8) -> Vec<usize> {
        let want = self
            .rules
            .balance
            .clinic
            .offer
            .max(usize::from(rank) / self.rules.balance.clinic.rank_div + 1)
            + 1;
        let mut g = ShipRng(
            (self.ai.seed as u32).wrapping_mul(self.day / self.rules.balance.clinic.stim_period),
        );
        let mut out: Vec<usize> = Vec::new();
        for _ in 0..100_000 {
            if out.len() >= want {
                break;
            }
            g.int(0, 0);
            let z = g.0;
            let i = 13 + (z % 12) as usize;
            if !out.contains(&i) && su(z) <= self.rules.balance.medicine.stimulants[i - 13].1 {
                out.push(i);
            }
        }
        out.sort_unstable();
        out
    }

    /// Срок стимулятора `i`, сутки: `Round((длит + Si[длит div 10, длит div 3](id станции + i + N div 13)) / м)`.
    fn stim_days(&self, st: ShipId, i: usize) -> i32 {
        let len = self.rules.balance.medicine.stimulants[i - 13].0;
        let (a, b) = (
            len / self.rules.balance.clinic.duration_max,
            len / self.rules.balance.clinic.duration_min,
        );
        let z = st
            .wrapping_add(i as u32)
            .wrapping_add(self.day / self.rules.balance.clinic.stim_period);
        let add = a + (z % (b - a + 1) as u32) as i32;
        (f64::from(len + add) / self.event_k()).round_ties_even() as i32
    }

    /// Цена стимулятора `i`: по уровню размера 2, `[малые деньги, 2 · средние]` владельца, разброс 50 %, зерно
    /// `(N div 13) · ЗГ · i`; с полисом не в пиратской звезде — пополам.
    pub fn stim_price(&self, sid: ShipId, st: ShipId, i: usize) -> i64 {
        let owner = self.mc_owner(st);
        let lo = self.galaxy_money(Size::Small, owner) as i32;
        let hi = self.rules.balance.clinic.price * self.galaxy_money(Size::Average, owner) as i32;
        let z = (self.day / self.rules.balance.clinic.stim_period)
            .wrapping_mul(self.ai.seed as u32)
            .wrapping_mul(i as u32);
        let price = i64::from(crate::probe::level_value(
            self.rules.balance.clinic.class,
            lo,
            hi,
            self.rules.balance.clinic.stim,
            z,
        ));
        if self.mc_policy(sid, st) {
            price / self.rules.balance.clinic.policy
        } else {
            price
        }
    }

    /// Стимуляторы: `MC1` + `MC2`/`MC3` (пиратская звезда — `…Pirate`, не член клана — `…PirateNoRank`) + `MC4`;
    /// предел — `max(активных, ⌊Sf((N div 70) · id станции; 0, 1) · (max(2, max(2, звание) + бонус) − 1)⌋ + 2)`; по
    /// пределу — сразу меню, иначе `MC5` со строками `MCStimInfo` и ответы «принять» по каждому и «нет».
    fn mc_stims(&self, sid: ShipId, st: ShipId) -> (String, Vec<TalkLine>) {
        let pre = "FormRuins.MC.Stimulants.";
        let Some(s) = self.ships.get(&sid) else {
            return (String::new(), Vec::new());
        };
        let pstar = self.mc_pirate_star(st);
        let member = s.ai.true_clan;
        let rank = if pstar { s.ai.pirate_rank } else { s.ai.rank };
        let money = i64::from(s.ai.money);
        let active = s
            .gear
            .health
            .iter()
            .skip(12)
            .take(12)
            .filter(|p| **p >= 100.0)
            .count() as i32;
        let bonus = self.ship_bonus(s, "bonStimCapacity") + bio_artifacts(self, s) as i32;
        let r = i32::from(rank);
        let k = crate::gov::sf(
            (self.day / self.rules.balance.clinic.limit_period).wrapping_mul(st),
            0.0,
            1.0,
        );
        let limit = active.max(
            (k * f64::from(
                self.rules
                    .balance
                    .clinic
                    .legal
                    .max(self.rules.balance.clinic.legal.max(r) + bonus)
                    - 1,
            ))
            .floor() as i32
                + self.rules.balance.clinic.legal,
        );
        let legal = self.rules.balance.clinic.legal.max(r);
        let suffix = match (pstar, member) {
            (false, _) => "",
            (true, true) => "Pirate",
            (true, false) => "PirateNoRank",
        };
        let mut text = self.lines(&format!("{pre}MC1"));
        if limit < legal {
            text = format!("{text}.\n{}", self.lines(&format!("{pre}MC3{suffix}")));
        } else {
            text = format!("{text} {}", self.lines(&format!("{pre}MC2{suffix}")));
        }
        text = format!("{text}\n{}", self.lines(&format!("{pre}MC4")));
        text = text
            .replace("<MaxStim>", &blue(&limit.to_string()))
            .replace("<CurStim>", &blue(&active.to_string()))
            .replace("<AddStim>", &blue(&(limit - active).to_string()))
            .replace("<LawStim>", &blue(&legal.to_string()))
            .replace("<Rank>", &blue(&self.rank_name(s.ai.rank)))
            .replace(
                "<PirateRank>",
                &blue(&self.pirate_rank_name(s.ai.pirate_rank)),
            );
        let cont = self.lines("FormRuins.I_Continue");
        if active >= limit {
            return (text, vec![self.section_line(0, &cont, Some(Sec::Menu))]);
        }
        let mut rows = Vec::new();
        let mut answers = Vec::new();
        for i in self.stim_offer(rank) {
            let name = self.lines(&format!("Illness.Stimulant.{}.Name", i - 13));
            let price = self.stim_price(sid, st, i);
            rows.push(
                self.lines(&format!("{pre}MCStimInfo"))
                    .replace("<StimName>", &blue(&name))
                    .replace(
                        "<StimText>",
                        &self.lines(&format!("Illness.Stimulant.{}.Text", i - 13)),
                    )
                    .replace("<Month>", &blue(&(self.stim_days(st, i) / 30).to_string()))
                    .replace("<Money>", &blue(&price.to_string())),
            );
            let busy = s.gear.health.get(i - 1).is_some_and(|p| *p >= 100.0);
            // Имя и цена — жёлтым: у
            // доступного ответа клиент красит их синим, у недоступного метки сняты и строка серая.
            let label = self
                .lines(&format!("{pre}PlayerStim"))
                .replace("<StimName>", &super::yellow(&name))
                .replace("<Money>", &super::yellow(&price.to_string()));
            let act = (!busy && price <= money).then_some(Sec::StimBuy(i));
            answers.push(self.section_line(answers.len() as u32, &label, act));
        }
        if !pstar {
            text = format!("{text}\n{}", self.lines(&format!("{pre}MC5MedPolicy")));
        }
        let mc5 = self.lines(&format!("{pre}MC5"));
        text = format!("{text}\n{}", mc5.replace("<MCStimInfo>", &rows.join("\n")));
        let no = self.lines(&format!("{pre}PlayerNo"));
        answers.push(self.section_line(answers.len() as u32, &no, Some(Sec::StimNo)));
        (text, answers)
    }
}
