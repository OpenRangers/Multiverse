//! Военная поддержка флагмана: игрок просит флагман военных
//! о «специальных способностях» за ноды — ремонт корпуса, ремонт снаряжения, приём доминаторских ошметков. Меню — по
//! расе пилота флагмана; после каждого пункта оно показывается снова. Тяг ГПСЧ нет, приказов флагман не получает.
//!
//! «Ноды» — сумма веса протоплазмы (вид 69) в трюме игрока; списание — с последних предметов трюма, частичное уменьшает
//! вес и цену пропорционально, затем берётся протоплазма со склада на планете посадки.
//!
//! Пункт — только если флагман узнаёт игрока: маскировка игрока на него не действует (`cloak::on_ordinary`).
//!
//! При нехватке узлов нажатие «да» оставляет предложение усиления на экране.

use crate::ai::relation::relation;
use crate::ai::view::{LABEL_MILITARY, View};
use crate::model::*;
use crate::ship_talk::{ShipAct, ShipLine, ShipTalk, level};
use crate::speed::{HULL, lerp_clamped};
use crate::talk::yellow;

/// Шаг меню военной поддержки.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Sup {
    /// «Хотелось бы воспользоваться твоими способностями» — отказы или меню.
    Ask,
    /// «Я передумал» — обычное меню.
    Cancel,
    /// «Нет» в любом пункте — меню поддержки.
    No,
    Hull,
    HullYes,
    Eq,
    EqYes,
    Sell,
    SellAll,
    SellSome,
    SellOne(u32),
    /// «Усиление» — вопрос и согласие.
    Buff,
    BuffYes,
}

/// Протоплазма — штучный товар-предмет, «ноды».
const PROTOPLASM: u8 = 69;
/// Бесполезный предмет (ошметки — бесполезные предметы доминаторов).
const USELESS: u8 = 70;
/// Производитель «доминаторы».
const OWNER_DOM: u8 = 5;
const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
const PRE: &str = "Talk.MilitarySupport.";

/// Ноды игрока — вес протоплазмы в трюме.
pub fn nodes(s: &Ship) -> i32 {
    s.gear
        .equipment
        .iter()
        .filter(|i| i.kind == PROTOPLASM && !i.installed)
        .map(|i| i.size.max(0))
        .sum()
}

/// Списать `n` нодов с последних предметов трюма: предмет целиком — убрать, частично — вес и цена пропорционально.
pub(crate) fn spend_nodes(s: &mut Ship, mut n: i32) {
    let mut k = s.gear.equipment.len();
    while n > 0 && k > 0 {
        k -= 1;
        let it = &mut s.gear.equipment[k];
        if it.kind != PROTOPLASM || it.installed || it.size <= 0 {
            continue;
        }
        if it.size <= n {
            n -= it.size;
            s.gear.equipment.remove(k);
        } else {
            let left = it.size - n;
            it.price = (f64::from(it.price) * f64::from(left) / f64::from(it.size))
                .round_ties_even() as i32;
            it.size = left;
            n = 0;
        }
    }
}

/// `Т = remap(техуровень галактики; 2 → 5, 8 → 1)`.
pub(crate) fn tech_k(w: &World) -> f64 {
    lerp_clamped(
        f64::from(crate::shopdata::tech_level(w)),
        w.rules.balance.stores.tech_min,
        w.rules.balance.stores.cost,
        w.rules.balance.stores.tech_max,
        1.0,
    )
}

/// Останки доминаторов — их «бесполезный предмет».
pub(crate) fn dominator_remains(it: &GearItem) -> bool {
    it.kind == USELESS && it.owner == OWNER_DOM
}

impl World {
    pub(crate) fn support_line(&self, me: &Ship, k: &Ship) -> Option<ShipLine> {
        let flagship = k.look.label == LABEL_MILITARY && k.ai.sub_kind == 1;
        (flagship && !crate::cloak::on_ordinary(self, me, k)).then(|| ShipLine {
            text: self.player_says(me, k, &format!("{PRE}PlayerAsk")),
            act: ShipAct::Support(Sup::Ask),
        })
    }

    /// Ответ на шаг меню поддержки; `None` — разговор кончается.
    pub(crate) fn support_answer(&mut self, me: ShipId, k: ShipId, sup: &Sup) -> Option<ShipTalk> {
        let key = |s: &str| format!("{PRE}{s}");
        Some(match sup {
            Sup::Ask => match self.support_refusal(me, k) {
                Some(r) => {
                    let text =
                        self.support_refusal_text(&self.ships[&me], &self.ships[&k], &key(r));
                    self.answer_menu(me, k, text)
                }
                None => {
                    let (i, s) = (&self.ships[&me], &self.ships[&k]);
                    let race = RACES
                        .get(s.race.clamp(0, 4) as usize)
                        .copied()
                        .unwrap_or("People");
                    let text = self
                        .ship_says(i, s, &key(&format!("Answer{race}")))
                        .replace("<ShipName>", &yellow(&s.name));
                    self.support_menu(me, k, text)
                }
            },
            Sup::Cancel => self.say_menu(me, k, &key("AfterCancel")),
            Sup::No => self.support_say(me, k, "AfterNo"),
            Sup::Hull => self.support_hull(me, k),
            Sup::HullYes => {
                let c = self.hull_nodes(me);
                let d = c.min(self.support_nodes(me));
                if c > 0 && d > 0 {
                    self.spend_support_nodes(me, d);
                    let s = self.ships.get_mut(&me)?;
                    let mut fixed = None;
                    if let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
                        let lack = f64::from((h.size - h.hp).max(0));
                        let r =
                            lerp_clamped(f64::from(d) / f64::from(c), 0.0, 0.01, 1.0, lack).ceil();
                        h.hp = (h.hp + r as i32).min(h.size);
                        // «Запрет починки» `+р`.
                        let avg = self.rules.hull_average_size;
                        crate::effects::add_effect_with(
                            &self.rules.balance.decay,
                            s,
                            crate::effects::NO_REPAIR,
                            r,
                            k,
                            avg,
                        );
                        fixed = Some(r as i32);
                    }
                    self.refresh(me);
                    self.set_talk_sound(me, "Sound.Repair");
                    // «Вспышка» ремонта — число «+р» после разговора.
                    if let Some(p) = self.players.values_mut().find(|p| p.ship == me) {
                        p.talk_repair = fixed;
                    }
                }
                self.support_say(me, k, "AfterRepairHull")
            }
            Sup::Eq => self.support_eq(me, k),
            Sup::EqYes => {
                let c = self.eq_nodes(me, k);
                let d = c.min(self.support_nodes(me));
                if c > 0 && d > 0 {
                    let frac = f64::from(d) / f64::from(c);
                    let ids = self.eq_to_repair(me, k);
                    self.spend_support_nodes(me, d);
                    let s = self.ships.get_mut(&me)?;
                    for it in s.gear.items_mut() {
                        if ids.contains(&it.id) {
                            it.condition = lerp_clamped(frac, 0.0, it.condition, 1.0, 100.0);
                            if it.condition > 0.0 {
                                it.broken = false;
                            }
                        }
                    }
                    self.refresh(me);
                    self.set_talk_sound(me, "Sound.Repair");
                }
                self.support_say(me, k, "AfterRepairEq")
            }
            Sup::Sell => self.support_sell(me, k),
            Sup::SellAll => {
                for (id, _, _) in self.remains(me) {
                    self.sell_remains(me, id);
                    self.set_talk_sound(me, "Sound.Sell");
                }
                self.support_say(me, k, "AfterSellRemains")
            }
            Sup::SellSome => self.sell_list(me, k),
            Sup::SellOne(id) => {
                self.sell_remains(me, *id);
                self.set_talk_sound(me, "Sound.Sell");
                if self.remains(me).is_empty() {
                    self.support_say(me, k, "AfterSellLastRemains")
                } else {
                    self.sell_list(me, k)
                }
            }
            Sup::Buff => {
                let had = crate::effects::effect(&self.ships[&me], crate::effects::BOOST) > 0.01;
                let text = self
                    .ship_says(&self.ships[&me], &self.ships[&k], &key("AnswerBuff"))
                    .replace("<Nodes>", &self.rules.balance.stores.nodes.to_string());
                let ok = if had { "BuffProlongateOk" } else { "BuffOk" };
                self.support_ask(me, k, text, &[(ok, Sup::BuffYes)])
            }
            Sup::BuffYes => {
                if self.support_nodes(me) < self.rules.balance.stores.nodes {
                    return self.support_answer(me, k, &Sup::Buff);
                }
                let avg = self.rules.hull_average_size;
                self.spend_support_nodes(me, self.rules.balance.stores.nodes);
                let s = self.ships.get_mut(&me)?;
                let had = crate::effects::effect(s, crate::effects::BOOST) > 0.01;
                crate::effects::add_effect_with(
                    &self.rules.balance.decay,
                    s,
                    crate::effects::BOOST,
                    self.rules.balance.stores.boost,
                    k,
                    avg,
                );
                self.refresh(me);
                self.set_talk_sound(me, "Sound.Buy");
                self.support_say(
                    me,
                    k,
                    if had {
                        "AfterBuffProlongate"
                    } else {
                        "AfterBuff"
                    },
                )
            }
        })
    }

    fn support_refusal(&self, me: ShipId, k: ShipId) -> Option<&'static str> {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let l = level(relation(&View::new(self), s, i));
        if l == 0 {
            Some("RefuseEnemy")
        } else if l <= self.rules.balance.stores.refuse {
            Some("RefuseWary")
        } else if (6..=8).contains(&i.ai.standing) {
            Some("RefusePirate")
        } else if (s.x - i.x).hypot(s.y - i.y) > self.rules.balance.stores.near {
            Some("RefuseDistance")
        } else {
            None
        }
    }

    /// Меню поддержки по расе пилота флагмана и «я передумал».
    fn support_menu(&self, me: ShipId, k: ShipId, text: String) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let line = |key: &str, sup: Sup| ShipLine {
            text: self.player_says(i, s, &format!("{PRE}{key}")),
            act: ShipAct::Support(sup),
        };
        let mut answers = Vec::new();
        // Малоки и пеленги — корпус; фэяне и гаальцы — снаряжение; пеленги, люди, фэяне — ошметки; малоки, люди,
        // гаальцы — усиление.
        if matches!(s.race, 0 | 1) {
            answers.push(line("PlayerSendRepairHull", Sup::Hull));
        }
        if matches!(s.race, 3 | 4) {
            answers.push(line("PlayerSendRepairEq", Sup::Eq));
        }
        if matches!(s.race, 1..=3) {
            answers.push(line("PlayerSendSellRemains", Sup::Sell));
        }
        if matches!(s.race, 0 | 2 | 4) {
            answers.push(line("PlayerSendGetBuff", Sup::Buff));
        }
        answers.push(line("Cancel", Sup::Cancel));
        ShipTalk {
            ship: k,
            text,
            answers,
            ..ShipTalk::default()
        }
    }

    /// Звук ответа поддержки игроку корабля `me`: клиент играет его с новым окном разговора.
    pub(crate) fn set_talk_sound(&mut self, me: ShipId, key: &str) {
        if let Some(p) = self.players.values_mut().find(|p| p.ship == me) {
            p.talk_sound = Some(key.to_string());
        }
    }

    fn support_say(&self, me: ShipId, k: ShipId, key: &str) -> ShipTalk {
        let text = self.ship_says(&self.ships[&me], &self.ships[&k], &format!("{PRE}{key}"));
        self.support_menu(me, k, text)
    }

    /// Вопрос с ответами «да» (`yes`, действие `act`) и «нет».
    fn support_ask(&self, me: ShipId, k: ShipId, text: String, yes: &[(&str, Sup)]) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let mut answers: Vec<ShipLine> = yes
            .iter()
            .map(|(key, sup)| ShipLine {
                text: self.player_says(i, s, &format!("{PRE}{key}")),
                act: ShipAct::Support(sup.clone()),
            })
            .collect();
        answers.push(ShipLine {
            text: self.player_says(i, s, &format!("{PRE}PlayerNo")),
            act: ShipAct::Support(Sup::No),
        });
        ShipTalk {
            ship: k,
            text,
            answers,
            ..ShipTalk::default()
        }
    }

    /// Плата за поддержку: трюм, затем склад на планете посадки.
    fn support_nodes(&self, me: ShipId) -> i32 {
        let s = &self.ships[&me];
        s.planet.map_or_else(
            || nodes(s),
            |p| self.service_nodes(me, (0, p)).min(i64::from(i32::MAX)) as i32,
        )
    }

    fn spend_support_nodes(&mut self, me: ShipId, count: i32) {
        if let Some(p) = self.ships[&me].planet {
            self.spend_service_nodes(me, (0, p), i64::from(count));
        } else if let Some(s) = self.ships.get_mut(&me) {
            spend_nodes(s, count);
        }
    }

    /// Цена ремонта корпуса `⌈(вес − прочность) / 10 · (1 + 0,002·з) · Т⌉`, `з` — «запрет починки» игрока.
    fn hull_nodes(&self, me: ShipId) -> i32 {
        let s = &self.ships[&me];
        let lack = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == HULL)
            .map_or(0, |h| (h.size - h.hp).max(0));
        let z = f64::from(crate::effects::effect(s, crate::effects::NO_REPAIR));
        (f64::from(lack) / self.rules.balance.stores.hull_div
            * (1.0 + self.rules.balance.stores.hull_rate * z)
            * tech_k(self))
        .ceil() as i32
    }

    fn support_hull(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let c = self.hull_nodes(me);
        self.repair_offer(me, k, c, "Hull", Sup::HullYes)
    }

    /// Ответ на «ремонт корпуса» или «снаряжения» (`what` — `Hull` / `Eq`) при цене `c`.
    fn repair_offer(&self, me: ShipId, k: ShipId, c: i32, what: &str, yes: Sup) -> ShipTalk {
        let n = self.support_nodes(me);
        let say = |key: &str| {
            self.ship_says(&self.ships[&me], &self.ships[&k], &format!("{PRE}{key}"))
                .replace("<Nodes>", &c.to_string())
        };
        if c <= 0 {
            return self.support_menu(me, k, say(&format!("AnswerNoNeedToRepair{what}")));
        }
        if n <= 0 {
            return self.support_menu(me, k, say(&format!("AnswerRepair{what}NoNodes")));
        }
        let ok = if n >= c {
            format!("Repair{what}Ok")
        } else {
            format!("Repair{what}PartialOk")
        };
        self.support_ask(me, k, say(&format!("AnswerRepair{what}")), &[(&ok, yes)])
    }

    /// Снаряжение к ремонту: надетое, кроме корпуса, состояние < 90 %; доминаторское — если знание техники флагмана не
    /// ниже уровня предмета − 2.
    fn eq_to_repair(&self, me: ShipId, k: ShipId) -> Vec<u32> {
        let know = i32::from(self.ships[&k].gear.tech_knowledge);
        let s = &self.ships[&me];
        s.gear
            .equipment
            .iter()
            .chain(s.gear.artifacts.iter())
            .filter(|i| {
                i.installed && i.kind != HULL && i.condition < self.rules.balance.stores.repair
            })
            .filter(|i| !self.node_weapon(i) && self.repair_tech(i, know))
            .map(|i| i.id)
            .collect()
    }

    /// Цена ремонта снаряжения `Round(Σ цена ремонта · 0,0025 · Т)`, не меньше 1 при ненулевой сумме.
    fn eq_nodes(&self, me: ShipId, k: ShipId) -> i32 {
        let ids = self.eq_to_repair(me, k);
        let s = &self.ships[&me];
        let sum: i64 = s
            .gear
            .equipment
            .iter()
            .chain(s.gear.artifacts.iter())
            .filter(|i| ids.contains(&i.id))
            .map(|it| crate::ai::buy::repair_price_with(&self.rules.balance.factors, it))
            .sum();
        if sum <= 0 {
            return 0;
        }
        ((sum as f64 * self.rules.balance.factors.workshop.nodes * tech_k(self)).round_ties_even()
            as i32)
            .max(1)
    }

    fn support_eq(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let c = self.eq_nodes(me, k);
        self.repair_offer(me, k, c, "Eq", Sup::EqYes)
    }

    /// Ошметки игрока: бесполезные предметы доминаторов в трюме, кроме нужных его квестам на доставку — предмет с любой
    /// привязкой к скрипту грузом квеста не считается. Итог — номер,
    /// цена приёма (`Round(1,5 · цена)`, если исследование серии не готово и серия не закрыта) и «дорогой».
    pub(crate) fn remains(&self, me: ShipId) -> Vec<(u32, u32, bool)> {
        let s = &self.ships[&me];
        let letters = &self.rules.quests.letters;
        let needed: Vec<&str> =
            s.ai.quests
                .iter()
                .filter(|q| q.kind == crate::gov::DELIVERY && !q.done)
                .filter_map(|q| {
                    letters
                        .get(usize::from(q.number))
                        .map(|l| l.sys_name.as_str())
                })
                .collect();
        s.gear
            .equipment
            .iter()
            .filter(|i| dominator_remains(i) && !i.installed)
            .filter(|i| {
                !needed.contains(&i.name.as_str()) || crate::ai::buy::script_link(self, i).is_some()
            })
            .map(|i| {
                let c = usize::from(i.dom_series);
                let cool = c < 3 && self.series_open(c);
                let price = if cool {
                    (self.rules.balance.stores.scrap * f64::from(i.price)).round_ties_even() as u32
                } else {
                    i.price.max(0) as u32
                };
                (i.id, price, cool)
            })
            .collect()
    }

    fn support_sell(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let list = self.remains(me);
        if list.is_empty() {
            return self.support_say(me, k, "AnswerNoRemains");
        }
        let sum: u64 = list.iter().map(|r| u64::from(r.1)).sum();
        let text = self
            .ship_says(
                &self.ships[&me],
                &self.ships[&k],
                &format!("{PRE}AnswerSellRemains"),
            )
            .replace("<Remains>", &list.len().to_string())
            .replace("<Cost>", &sum.to_string());
        let mut yes = vec![("SellRemainsSellAll", Sup::SellAll)];
        if list.len() > 1 {
            yes.push(("SellRemainsSellSome", Sup::SellSome));
        }
        self.support_ask(me, k, text, &yes)
    }

    /// Список ошметков по одному: «имя (цена cr)», у дорогих — пометка `ItemsCool`, цена и пометка жёлтым; те же строки
    /// с номером «`n`) » — в тексте собеседника, под вопросом.
    fn sell_list(&self, me: ShipId, k: ShipId) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let cool = self
            .lines_opt(&format!("{PRE}ItemsCool"))
            .unwrap_or_default();
        let mut text = self.ship_says(i, s, &format!("{PRE}AnswerSellSomeRemains"));
        let mut answers: Vec<ShipLine> = self
            .remains(me)
            .into_iter()
            .enumerate()
            .map(|(n, (id, price, c))| {
                let name =
                    i.gear
                        .equipment
                        .iter()
                        .find(|x| x.id == id)
                        .map_or(String::new(), |x| {
                            self.lines_opt(&format!("UselessItems.{}.Name", x.name))
                                .unwrap_or_else(|| x.name.clone())
                        });
                let mut t = format!("{name} ({} cr)", yellow(&price.to_string()));
                if c {
                    t.push(' ');
                    t.push_str(&yellow(&cool));
                }
                text.push_str(&format!("\r\n{}) {t}", n + 1));
                ShipLine {
                    text: t,
                    act: ShipAct::Support(Sup::SellOne(id)),
                }
            })
            .collect();
        answers.push(ShipLine {
            text: self.player_says(i, s, &format!("{PRE}PlayerNo")),
            act: ShipAct::Support(Sup::No),
        });
        ShipTalk {
            ship: k,
            text,
            answers,
            ..ShipTalk::default()
        }
    }

    /// Продать ошметок `id`: деньги игроку, вес — в исследование его серии (готова или закрыта — поровну между
    /// открытыми сериями).
    fn sell_remains(&mut self, me: ShipId, id: u32) {
        let Some((_, price, _)) = self.remains(me).into_iter().find(|r| r.0 == id) else {
            return;
        };
        let Some(s) = self.ships.get_mut(&me) else {
            return;
        };
        let Some(k) = s.gear.equipment.iter().position(|i| i.id == id) else {
            return;
        };
        let it = s.gear.equipment.remove(k);
        s.ai.money = s.ai.money.saturating_add(price);
        self.feed_research(&it);
        // Продажа останков показателей не пересчитывает: перегруженный стоит
        // до экрана корабля или карты галактики.
        self.keep_measures = true;
    }

    /// Флагман подобрал останки доминаторов: сразу деньги — втрое, если серия ещё
    /// исследуется, иначе вдвое — и материал исследования; на корабле предмет не остаётся.
    pub(crate) fn flagship_salvage(&mut self, id: ShipId, it: &GearItem) -> bool {
        let flagship = (self.ships.get(&id))
            .is_some_and(|s| s.look.label == LABEL_MILITARY && s.ai.sub_kind == 1);
        if !flagship || !dominator_remains(it) {
            return false;
        }
        let c = usize::from(it.dom_series);
        let stores = &self.rules.balance.stores;
        let mut price = f64::from(it.price) * stores.flag_scrap;
        if c < 3 && self.series_open(c) {
            price *= stores.scrap;
        }
        self.feed_research(it);
        if let Some(s) = self.ships.get_mut(&id) {
            s.ai.money = s.ai.money.saturating_add(price.round_ties_even() as u32);
        }
        true
    }

    /// Вес останков — в исследование их серии; готова или закрыта — поровну между открытыми.
    fn feed_research(&mut self, it: &GearItem) {
        let mass = it.size.max(0) as u32;
        let c = usize::from(it.dom_series);
        if c < 3 && self.series_open(c) {
            self.ai.research[c].1 = self.ai.research[c].1.saturating_add(mass);
        } else {
            let open: Vec<usize> = (0..3).filter(|&c| self.series_open(c)).collect();
            if !open.is_empty() {
                let part = mass / open.len() as u32;
                for c in open {
                    self.ai.research[c].1 = self.ai.research[c].1.saturating_add(part);
                }
            }
        }
    }
}
