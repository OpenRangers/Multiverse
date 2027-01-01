//! Улучшение предмета на базе союзных доминаторов `CB` и на научной базе: список предметов «как у нового», цена, вид и подвид, сама операция — `crate::ai::buy::improve_as`. На `CB` — цена крупного улучшения со скидкой пиратских услуг, вид и подвид по номеру
//! предмета; на научной базе — вид выбирает игрок (недоступный не показывается), у двигателя, захвата и орудия —
//! ещё показатель (`Items.<категория>.Detail.<n>`, у ракетных орудий без вопроса). Узлы у доминаторских предметов —
//! протоплазма трюма и склада у станции.
//!
//! После обычного снаряжения идут корпуса упакованных транклюкаторов.
//! Для них проверяются показатели и BlockImp, без проверки знаний игрока.

use super::StationTalk;
use super::menu::Sec;
use crate::ai::shop::OFFER_WEAPON;
use crate::model::*;
use crate::speed::{HULL, WEAPON_FIRST, WEAPON_LAST};

/// Шаг разговора улучшения.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Imp {
    /// Строка меню: пояснение базы и «какие вещи вы можете улучшить?».
    Ask,
    /// Список предметов.
    List,
    /// Выбран предмет (номер): цена и «согласен» / «отказываюсь».
    Pick(u32),
    /// `CB`: «я согласен».
    Yes(u32),
    /// Научная база: выбран вид (0 малое, 1 среднее, 2 крупное) — вопрос о показателе или сразу улучшение.
    Grade(u32, u32),
    /// Научная база: улучшить видом и подвидом (`None` — не задан).
    Do(u32, u32, Option<u8>),
    /// «Отказываюсь» и «ничего не буду выбирать».
    No,
    /// «Нет, спасибо» после улучшения.
    RepeatNo,
}

fn is_weapon(kind: u8) -> bool {
    (WEAPON_FIRST..=WEAPON_LAST).contains(&kind)
}

/// Вид улучшения на `CB` по номеру предмета: `(Id div 3) mod 6` = 0 — крупное (2), 1…2 — среднее (1), иначе
/// малое (0); подвид — `Id mod 2 + 1`.
pub fn cb_grade(id: u32) -> (u32, u8) {
    let grade = match (id / 3) % 6 {
        0 => 2,
        1 | 2 => 1,
        _ => 0,
    };
    (grade, (id % 2 + 1) as u8)
}

impl World {
    /// Текст `FormRuins.<вид станции>.Improvement.<n>`.
    fn imp(&self, kind: &str, n: &str) -> String {
        self.lines(&format!("FormRuins.{kind}.Improvement.{n}"))
    }

    /// Прибавка микромодуля предмета по ключу `bon…`: обычного, у орудий ещё особого.
    fn imp_bonus(&self, it: &GearItem, key: &str) -> i64 {
        let of = |m: &Option<ModRef>| {
            m.as_ref()
                .and_then(|m| self.template(m))
                .and_then(|t| t.bon.get(key).copied())
                .map_or(0, i64::from)
        };
        of(&it.mm)
            + if is_weapon(it.kind) {
                of(&it.special)
            } else {
                0
            }
    }

    /// Множитель веса модуля (`Size`, проценты; нет — 100).
    pub(crate) fn imp_size_pct(&self, m: &Option<ModRef>) -> Option<i32> {
        self.rules.shop.module_by(m.as_ref()?).map(|t| t.size)
    }

    /// «Показатели как у нового»: показатели предмета за вычетом прибавок модулей совпадают со свежим
    /// предметом того же вида, уровня, веса и производителя (`loot::equipment`); корпус — броня = `mAlloy[Ур]`; бак —
    /// ожидаемый вес по ёмкости с множителями `Size` модулей отличается от веса не больше чем на 1.
    pub fn as_new(&self, it: &GearItem) -> bool {
        let tables = &self.rules.shop;
        let b = |key: &str| self.imp_bonus(it, key);
        let lv = i32::from(it.tech).clamp(1, 8);
        let level = |key: &str| crate::loot::level_value(tables, key, lv);
        if it.kind == HULL {
            return i64::from(it.armor) - b("bonHull")
                == level("Hull.mAlloy").round_ties_even() as i64;
        }
        let weapon = is_weapon(it.kind);
        if !weapon && !(43..=49).contains(&it.kind) {
            return false;
        }
        let economy = &self.rules.balance.economy;
        let fresh = match self.custom_of(it) {
            Some(c) => {
                crate::loot::custom_weapon_item(economy, c, lv as u8, it.size, it.owner, it.id)
            }
            // Своё орудие без описания сравнить не с чем.
            None if it.kind == crate::custom_weapons::KIND => return false,
            None => crate::loot::equipment_with(
                (tables, economy),
                if weapon { OFFER_WEAPON } else { it.kind },
                if weapon { it.kind - 49 } else { 0 },
                lv,
                it.size,
                it.owner,
                it.id,
            ),
        };
        match it.kind {
            43 => {
                let avg = tables
                    .item_avg_size
                    .get("FuelTanks")
                    .copied()
                    .unwrap_or(40.0);
                let cap = i64::from(it.cap) - b("bonFuel");
                let mut w = ((cap as f64 - level("FuelTanks.mCapacity")) * avg
                    / self.rules.balance.desk.capacity)
                    .round_ties_even();
                for m in [&it.mm, &it.special] {
                    if let Some(p) = self.imp_size_pct(m) {
                        w = (w * f64::from(p) / 100.0).round_ties_even();
                    }
                }
                (w - f64::from(it.size)).abs() <= 1.0
            }
            44 => {
                i64::from(it.speed) - b("bonSpeed") == i64::from(fresh.speed)
                    && i64::from(it.jump_range()) - b("bonJump") == i64::from(fresh.jump_range())
            }
            45 => i64::from(it.radar) - b("bonRadar") == i64::from(fresh.radar),
            46 => i64::from(it.scan_level()) - b("bonScan") == i64::from(fresh.scan_level()),
            47 => i64::from(it.droid) - b("bonDroid") == i64::from(fresh.droid),
            48 => {
                i64::from(it.hook_power) - b("bonHook") == i64::from(fresh.hook_power)
                    && i64::from(it.hook_range) - b("bonHookRadius") == i64::from(fresh.hook_range)
            }
            49 => {
                let pct = |k: Option<f64>| (k.unwrap_or(1.0) * 100.0).round_ties_even() as i64;
                pct(it.defense) + b("bonDef") == pct(fresh.defense)
            }
            _ => {
                let class = crate::ai::buy::weapon_of(self, it).map_or(9, |w| w.1);
                let key = ["bonWEnergy", "bonWSplinter", "bonWMissile"]
                    [usize::from(class.clamp(9, 11) - 9)];
                i64::from(it.dmg_max) == i64::from(fresh.dmg_max) + b(key)
                    && i64::from(it.range) == i64::from(fresh.range) + b("bonWRadius")
            }
        }
    }

    /// Уровень предмета для «знания техники»: у орудия — `TechLevel` вида или описания, иначе поле «техника».
    fn imp_level(&self, it: &GearItem) -> i32 {
        if let Some(c) = self.custom_of(it) {
            return c.tech.into();
        }
        if is_weapon(it.kind) {
            let t = crate::loot::level_value(
                &self.rules.shop,
                &format!("Weapon.{}.TechLevel", it.kind - 49),
                1,
            );
            if t > 0.0 {
                return t.round_ties_even() as i32;
            }
        }
        i32::from(it.tech)
    }

    /// Предмет корабля игрока годен к улучшению: вид 42…68, «как у нового», игрок годен по технологии
    /// (`уровень − 4 ≤ знание` у предметов доминаторов) и умеет его чинить (корпус или `max(техника, TechLevel) − 2 ≤
    /// знание` у доминаторских).
    pub fn improvable(&self, s: &Ship, it: &GearItem) -> bool {
        if !(HULL..=WEAPON_LAST).contains(&it.kind)
            || self.rules.shop.blocks_improvement(it)
            || !self.as_new(it)
        {
            return false;
        }
        // «Знание техники без ограничений» — годно и чинится всё.
        if it.owner != 5 || self.rule_on(21) {
            return true;
        }
        let tk = i32::from(s.gear.tech_knowledge);
        let use_ok = self.imp_level(it) - self.rules.balance.propulsion.tech_gap <= tk;
        let repair_ok = it.kind == HULL
            || i32::from(it.tech).max(self.imp_level(it)) - self.rules.balance.desk.repair_gap
                <= tk;
        use_ok && repair_ok
    }

    /// Список улучшения: предметы корабля по порядку (надетые и в трюме, с корпусом).
    fn imp_items(&self, sid: ShipId) -> Vec<(&GearItem, &GearItem)> {
        let Some(s) = self.ships.get(&sid) else {
            return Vec::new();
        };
        // Первый предмет определяет цену и улучшение, второй — название строки.
        let packed = s
            .gear
            .artifacts
            .iter()
            .filter(|art| art.kind == crate::drone::ART_TRANCLUCATOR)
            .filter_map(|art| {
                let drone = self.drone_records.get(&art.id)?;
                let hull = drone.gear.equipment.iter().find(|i| i.kind == HULL)?;
                (self.as_new(hull) && !self.rules.shop.blocks_improvement(hull))
                    .then_some((hull, art))
            });
        s.gear
            .equipment
            .iter()
            .filter(|it| self.improvable(s, it))
            .map(|it| (it, it))
            .chain(packed)
            .collect()
    }

    /// Цена крупного улучшения `Ц = rd10(цена · 1,2)`, к оплате со скидкой `d`, узлы (у предметов доминаторов —
    /// `Round(Ц · 0,015)` и со скидкой).
    fn imp_price(&self, sid: ShipId, it: &GearItem) -> (i64, i64, i64, i64, i64) {
        let d = self.ships.get(&sid).map_or(0, |s| self.pirate_discount(s));
        let c = crate::loot::rd10(f64::from(it.price) * self.rules.balance.improvement.cost[2]);
        let cut = |x: f64| (x * (100 - d) as f64 / 100.0).round_ties_even() as i64;
        let pay = cut(c as f64);
        let (nodes, nodes_pay) = if it.owner == 5 {
            (
                (c as f64 * self.rules.balance.improvement.cb_node_rate).round_ties_even() as i64,
                cut(c as f64 * self.rules.balance.improvement.cb_node_rate),
            )
        } else {
            (0, 0)
        };
        (c, pay, d, nodes, nodes_pay)
    }

    fn imp_talk(
        &self,
        sid: ShipId,
        st: ShipId,
        text: &str,
        answers: Vec<super::TalkLine>,
    ) -> StationTalk {
        StationTalk {
            station: st,
            text: self.fill(sid, st, text),
            answers,
            exit: None,
            planet: None,
            overlay: None,
            bind: None,
            menu: false,
            background: None,
            video: None,
        }
    }

    fn imp_menu(&self, sid: ShipId, st: ShipId, text: &str) -> StationTalk {
        let cont = self.lines("FormRuins.I_Continue");
        let answers = vec![self.section_line(0, &cont, Some(Sec::Menu))];
        self.imp_talk(sid, st, text, answers)
    }

    /// Цены научной базы: малое, среднее, крупное `rd10(цена · 0,3 / 0,6 / 1,2)`; узлы у предметов
    /// доминаторов — `Round(Ц · 0,01)`.
    fn sb_prices(&self, it: &GearItem) -> [(i64, i64); 3] {
        self.rules.balance.improvement.cost.map(|k| {
            let c = crate::loot::rd10(f64::from(it.price) * k);
            let n = if it.owner == 5 {
                (c as f64 * self.rules.balance.improvement.node_rate).round_ties_even() as i64
            } else {
                0
            };
            (c, n)
        })
    }

    /// Показатели научной базы: (номер `n`, текст `Items.<категория>.Detail.<n>`) у двигателя, захвата
    /// и орудия, пока ключ есть; у ракетных орудий вариант 2 пропускается.
    fn sb_details(&self, it: &GearItem) -> Vec<(u8, String)> {
        let cat = match it.kind {
            44 => "Engine",
            48 => "CargoHook",
            k if is_weapon(k) => "Weapon",
            _ => return Vec::new(),
        };
        let missile = self.missile_gun(it);
        (1..=9u8)
            .map_while(|n| {
                self.lines_opt(&format!("Items.{cat}.Detail.{n}"))
                    .map(|t| (n, t))
            })
            .filter(|(n, _)| !(missile && *n == 2))
            .collect()
    }

    /// Улучшить предмет игрока: деньги − `pay`, узлы − `nodes`, операция видом `grade` и подвидом `sub`, пересчёт
    /// корабля. Итог — короткое имя вида предмета строчными (`<ShortName>`).
    #[allow(clippy::too_many_arguments)]
    fn imp_apply(
        &mut self,
        sid: ShipId,
        st: ShipId,
        it: &GearItem,
        pay: i64,
        nodes: i64,
        grade: u32,
        sub: Option<u8>,
    ) -> String {
        let weapon = if is_weapon(it.kind) { it.kind - 49 } else { 0 };
        let mut item = it.clone();
        let v = crate::ai::view::View::new(self);
        crate::ai::buy::improve_as(&v, &mut item, weapon, grade, sub);
        // Для упакованного дрона строка привязана к артефакту, а меняется корпус в записи корабля.
        let Some((_, label)) = self.imp_items(sid).into_iter().find(|(h, _)| h.id == it.id) else {
            return String::new();
        };
        let packed = (label.kind == crate::drone::ART_TRANCLUCATOR).then_some(label.id);
        let Some(s) = self.ships.get_mut(&sid) else {
            return String::new();
        };
        let owner = match packed {
            Some(key) => self.drone_records.get_mut(&key),
            None => Some(&mut *s),
        };
        let Some(slot) = owner.and_then(|o| o.gear.equipment.iter_mut().find(|i| i.id == it.id))
        else {
            return String::new();
        };
        *slot = item;
        s.ai.money = (i64::from(s.ai.money) - pay).max(0) as u32;
        self.spend_service_nodes(sid, (1, st), nodes);
        self.refresh(sid);
        self.script_log.push(format!(
            "улучшение: игрок {sid}, станция {st}, предмет {}, вид {grade}, подвид {sub:?}, {pay} cr, узлов {nodes}",
            it.id
        ));
        self.lines(&format!(
            "Items.{}.ShortName",
            match it.kind {
                HULL => "Hull",
                43..=49 => crate::ai::shop::GEAR_BLOCKS[usize::from(it.kind - 43)],
                _ => "Weapon",
            }
        ))
        .to_lowercase()
    }

    /// Ответы «ещё» и «нет, спасибо» после улучшения.
    fn imp_repeat(&self, kind: &str) -> Vec<super::TalkLine> {
        vec![
            self.section_line(
                0,
                &self.imp(kind, "PlayerRepeatOk"),
                Some(Sec::Imp(Imp::List)),
            ),
            self.section_line(
                1,
                &self.imp(kind, "PlayerRepeatNo"),
                Some(Sec::Imp(Imp::RepeatNo)),
            ),
        ]
    }

    /// Улучшение: пояснение, список, цена, согласие, «ещё»; на научной базе — ещё вид и показатель.
    pub(super) fn improve_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        step: &Imp,
    ) -> Option<StationTalk> {
        if self.ships.get(&sid)?.ai.route_star != 0 {
            return None;
        }
        let kind = self.station_kind(st).to_string();
        let kind = kind.as_str();
        let cb = kind == "CB";
        let sec = |i: Imp| Some(Sec::Imp(i));
        let find = |w: &World, id: u32| {
            w.imp_items(sid)
                .into_iter()
                .find(|(i, _)| i.id == id)
                .map(|(i, _)| i.clone())
        };
        match step {
            Imp::Ask => {
                let answers =
                    vec![self.section_line(0, &self.imp(kind, "PlayerAsk"), sec(Imp::List))];
                let t = self.imp(kind, &format!("{kind}Answer"));
                Some(self.imp_talk(sid, st, &t, answers))
            }
            Imp::List => {
                let items = self.imp_items(sid);
                let rows: Vec<String> = items
                    .iter()
                    .enumerate()
                    .map(|(n, (it, name))| {
                        let row = self
                            .imp(kind, "ItemReadyForImprovement")
                            .replace("<ItemName>", &self.item_name(name))
                            .replace("<Money>", &crate::talk::yellow(&it.price.to_string()));
                        // Каждая запись начинается с переноса, включая первую.
                        format!("\r\n{}) {row}", n + 1)
                    })
                    .collect();
                let list = self
                    .imp(kind, &format!("{kind}SeeItems"))
                    .replace("<ListItems>", &rows.concat());
                if items.is_empty() {
                    let none = self.imp(kind, &format!("{kind}SeeItemsNotHaveItems"));
                    return Some(self.imp_menu(sid, st, &format!("{list}\r\n{none}")));
                }
                let have = self.imp(kind, &format!("{kind}SeeItemsHaveItems"));
                let text = format!("{list}\r\n{have}");
                let mut answers = Vec::new();
                // Нумерация есть только в тексте станции. В ответах — одно имя.
                for (it, name) in &items {
                    let label = self.item_name(name);
                    answers.push(self.section_line(
                        answers.len() as u32,
                        &label,
                        sec(Imp::Pick(it.id)),
                    ));
                }
                answers.push(self.section_line(
                    answers.len() as u32,
                    &self.imp(kind, "PlayerNothing"),
                    sec(Imp::No),
                ));
                Some(self.imp_talk(sid, st, &text, answers))
            }
            Imp::Pick(id) if cb => {
                let it = find(self, *id)?;
                let (c, pay, d, nodes, nodes_pay) = self.imp_price(sid, &it);
                let s = self.ships.get(&sid)?;
                let key = if it.owner == 5 {
                    "CBNeedCostImprovementNodes"
                } else {
                    "CBNeedCostImprovement"
                };
                let text = self
                    .imp(kind, key)
                    .replace("<FullName>", &super::yellow(&self.item_name(&it)))
                    .replace("<MoneyDiscount>", &super::number(pay))
                    .replace("<Money>", &crate::talk::yellow(&c.to_string()))
                    .replace("<Discount>", &super::number(d))
                    .replace("<NodesDiscount>", &super::number(nodes_pay))
                    .replace("<Nodes>", &super::number(nodes));
                let can =
                    pay <= i64::from(s.ai.money) && nodes_pay <= self.service_nodes(sid, (1, st));
                let answers = vec![
                    self.section_line(
                        0,
                        &self.imp(kind, "PlayerOk"),
                        can.then_some(Sec::Imp(Imp::Yes(*id))),
                    ),
                    self.section_line(1, &self.imp(kind, "PlayerNo"), sec(Imp::No)),
                ];
                Some(self.imp_talk(sid, st, &text, answers))
            }
            Imp::Pick(id) => {
                let it = find(self, *id)?;
                let prices = self.sb_prices(&it);
                let money = i64::from(self.ships.get(&sid)?.ai.money);
                let have = self.service_nodes(sid, (1, st));
                let key = if it.owner == 5 {
                    "SBNeedCostImprovementNodes"
                } else {
                    "SBNeedCostImprovement"
                };
                let mut text = self
                    .imp(kind, key)
                    .replace("<FullName>", &super::yellow(&self.item_name(&it)))
                    .replace("<Money>", &crate::talk::yellow(&it.price.to_string()));
                for (g, name) in ["Min", "Average", "Max"].iter().enumerate() {
                    text = text
                        .replace(&format!("<{name}>"), &super::number(prices[g].0))
                        .replace(&format!("<{name}Node>"), &super::number(prices[g].1));
                }
                // Ответы — крупное, среднее, малое; недоступный не показывается.
                let mut answers = Vec::new();
                for (g, name) in [(2, "Max"), (1, "Average"), (0, "Min")] {
                    let (c, n) = prices[g];
                    if c <= money && n <= have {
                        answers.push(self.section_line(
                            answers.len() as u32,
                            &self.imp(kind, &format!("PlayerOk{name}")),
                            sec(Imp::Grade(*id, g as u32)),
                        ));
                    }
                }
                answers.push(self.section_line(
                    answers.len() as u32,
                    &self.imp(kind, "PlayerNo"),
                    sec(Imp::No),
                ));
                Some(self.imp_talk(sid, st, &text, answers))
            }
            Imp::Yes(id) => {
                let it = find(self, *id)?;
                let (_, pay, _, _, nodes_pay) = self.imp_price(sid, &it);
                let s = self.ships.get(&sid)?;
                if pay > i64::from(s.ai.money) || nodes_pay > self.service_nodes(sid, (1, st)) {
                    let t = self.lines("FormRuins.SB.Improvement.SBAfterRepeatNo");
                    return Some(self.imp_menu(sid, st, &t));
                }
                let (grade, sub) = cb_grade(*id);
                let short = self.imp_apply(sid, st, &it, pay, nodes_pay, grade, Some(sub));
                self.station_sound(sid, "Sound.Sell");
                let text = self.imp(kind, "CBAfterOk").replace("<ShortName>", &short);
                Some(self.imp_talk(sid, st, &text, self.imp_repeat(kind)))
            }
            Imp::Grade(id, g) => {
                let it = find(self, *id)?;
                let details = self.sb_details(&it);
                if details.len() < 2 {
                    return self.improve_step(sid, st, &Imp::Do(*id, *g, None));
                }
                let mut answers = Vec::new();
                for (n, attr) in &details {
                    answers.push(self.section_line(
                        answers.len() as u32,
                        &self.imp(kind, "PlayerDetailOk").replace("<Attr>", attr),
                        sec(Imp::Do(*id, *g, Some(*n))),
                    ));
                }
                answers.push(self.section_line(
                    answers.len() as u32,
                    &self.imp(kind, "PlayerDetailNo"),
                    sec(Imp::No),
                ));
                let t = self.imp(kind, "SBDetailImprovement");
                Some(self.imp_talk(sid, st, &t, answers))
            }
            Imp::Do(id, g, sub) => {
                let it = find(self, *id)?;
                let g = (*g).min(2);
                let (c, n) = self.sb_prices(&it)[g as usize];
                let money = i64::from(self.ships.get(&sid)?.ai.money);
                if c > money || n > self.service_nodes(sid, (1, st)) {
                    let t = self.imp(kind, "SBAfterRepeatNo");
                    return Some(self.imp_menu(sid, st, &t));
                }
                let short = self.imp_apply(sid, st, &it, c, n, g, *sub);
                self.station_sound(sid, "Sound.Sell");
                let after = ["SBAfterOkMin", "SBAfterOkAverage", "SBAfterOkMax"][g as usize];
                let text = self.imp(kind, after).replace("<ShortName>", &short);
                Some(self.imp_talk(sid, st, &text, self.imp_repeat(kind)))
            }
            Imp::No => {
                let t = self.imp(kind, &format!("{kind}AnswerNothing"));
                Some(self.imp_menu(sid, st, &t))
            }
            Imp::RepeatNo => {
                let t = self.imp(kind, &format!("{kind}AfterRepeatNo"));
                Some(self.imp_menu(sid, st, &t))
            }
        }
    }
}
