//! Научная база: «Хочу помочь антидоминаторским исследованиям» и «купить технологию против …».
//!
//! - **Отделы** (`Scn`): по серии — материал, эффективность и расчётное время или «исследования завершены»; отдел
//!   есть у серии, которая не закрыта и не готова, и активен, если в трюме есть не надетый предмет доминаторов.
//! - **Сдача** в отдел серии `с`: «все ошметки» этой серии (по `2 · цена`), «всё оборудование» доминаторов (по цене),
//!   один предмет списка (бесполезный серии `с` — `2 · цена`); материал серии `с` += масса всего сданного, деньги игроку.
//! - **Технология** против серии — разовая покупка по цене от «огромных денег» и богатства игрока: программа 1…3 := 1.
//!
//! Письмо действующего задания на доставку можно сдать поштучно. Массовая сдача сохраняет его в трюме.
//! После сдачи пересчитываются характеристики корабля, звук продажи приходит с ответом.

use super::menu::Sec;
use super::{StationTalk, TalkLine};
use crate::ai::galaxy::research_rate_with;
use crate::model::*;
use crate::shipcmd::own_hull;

/// Серии 0…2: имя в ключах, номер дня завершения серии в ходах боссов, множитель цены технологии.
pub(crate) const SERIES: [(&str, usize, f64); 3] =
    [("Blazer", 10, 1.0), ("Keller", 9, 1.4), ("Terron", 8, 1.8)];
/// Производитель «доминаторы».
const OWNER_DOM: u8 = 5;
const PRE: &str = "FormRuins.SB.Scn.";

/// Что сдаётся в отдел.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Give {
    /// «Все ошметки» серии отдела.
    AllUseless,
    /// «Всё оборудование» доминаторов любой серии.
    AllEq,
    /// Один предмет (номер предмета).
    One(u32),
}

/// Не установленные предметы доминаторов: свой корпус — первый в списке — на корабле и без отметки
/// «надет», запасной лежит в трюме.
fn dom_hold(eq: &[GearItem]) -> impl Iterator<Item = &GearItem> {
    let hull = own_hull(eq);
    eq.iter()
        .filter(move |i| i.owner == OWNER_DOM && !i.installed && Some(i.id) != hull)
}

/// Годен в сдачу: предмет доминаторов трюма, не «нельзя выбросить», без своей фракции.
fn givable(eq: &[GearItem]) -> Vec<u32> {
    dom_hold(eq)
        .filter(|i| !i.no_drop && i.faction.is_empty())
        .map(|i| i.id)
        .collect()
}

/// Бесполезный предмет доминаторов серии `c`.
fn useless_of(it: &GearItem, c: usize) -> bool {
    it.kind == 70 && it.owner == OWNER_DOM && usize::from(it.dom_series) == c
}

/// «Ошметок» серии `c` — бесполезный предмет этой серии с данными обломков `Remains_…`.
fn remains_of(it: &GearItem, c: usize) -> bool {
    useless_of(it, c) && it.name.starts_with("Remains_")
}

/// Разряд в списке отдела `c`: 5 — бесполезный серии `c`, 4 — бесполезный другой серии, 3 — прочее
/// снаряжение, 2 — штучный товар-предмет (протоплазма и подобные), 1 — микромодуль.
fn rank(it: &GearItem, c: usize) -> u8 {
    match it.kind {
        70 if useless_of(it, c) => 5,
        70 => 4,
        69 | 75 => 2,
        71 => 1,
        _ => 3,
    }
}

/// Предметы отдела `c` — номера в снаряжении: годные в сдачу, не корпус; по разряду, цене и массе по
/// убыванию, при равенстве раньше стоящий в трюме дальше.
fn items(s: &Ship, c: usize) -> Vec<usize> {
    let eq = &s.gear.equipment;
    let ids = givable(eq);
    let mut v: Vec<usize> = (0..eq.len())
        .filter(|&i| ids.contains(&eq[i].id) && eq[i].kind != crate::speed::HULL)
        .collect();
    v.sort_by(|&a, &b| {
        let (x, y) = (&eq[a], &eq[b]);
        (rank(y, c), y.price, y.size, b).cmp(&(rank(x, c), x.price, x.size, a))
    });
    v
}

impl World {
    /// Серия `c` закрыта: день её завершения в ходах боссов не 0.
    pub(crate) fn series_closed(&self, c: usize) -> bool {
        self.ai.boss_turns.get(SERIES[c].1).is_some_and(|d| *d != 0)
    }

    /// Серия `c` открыта: исследование не готово и серия не закрыта.
    pub(crate) fn series_open(&self, c: usize) -> bool {
        !self.series_ready(c) && !self.series_closed(c)
    }

    /// Исследование серии `c` готово (прогресс дошёл до 100).
    fn series_ready(&self, c: usize) -> bool {
        self.ai.research[c].0 >= 100.0
    }

    /// Строка «помочь исследованиям»: хоть одна серия не закрыта и не у всех трёх исследование готово.
    pub(super) fn science_open(&self) -> bool {
        (0..3).any(|c| !self.series_closed(c)) && !(0..3).all(|c| self.series_ready(c))
    }

    /// Приветствие научной базы «после исследований»: готовы все три исследования или закрыты все три серии.
    pub(super) fn science_done(&self) -> bool {
        (0..3).all(|c| self.series_ready(c)) || (0..3).all(|c| self.series_closed(c))
    }

    /// Строка «купить технологию против серии `c`»: серия не закрыта, исследование готово, у игрока нет
    /// программы `c + 1`.
    pub(super) fn tech_offer(&self, sid: ShipId, c: usize) -> bool {
        !self.series_closed(c)
            && self.series_ready(c)
            && self
                .ships
                .get(&sid)
                .is_some_and(|s| s.ai.programs[c + 1] <= 0)
    }

    /// Цена технологии: `⌊Round(min(2 · огромные(2), ⌊Б / 30⌋) · кц) / 100⌋ · 100`; `Б` — текущее богатство
    /// корабля (поле богатства у игрока в мире не пересчитывается).
    fn tech_price(&self, s: &Ship, c: usize) -> i64 {
        let huge = self.galaxy_money(crate::money::Size::Huge, 2);
        let w =
            (self.ship_wealth(s).max(0.0) / self.rules.balance.services.tech_div).floor() as i64;
        let x = ((self.rules.balance.services.tech_max * huge).min(w) as f64
            * self.rules.balance.services.tech_cost[c])
            .round_ties_even() as i64;
        x / 100 * 100
    }

    /// Сведения отделов (`Scn.SBSectionInfo`): по серии — материал, эффективность и расчётное время или «завершены».
    fn science_info(&self) -> String {
        let mut t = self.lines(&format!("{PRE}SBSectionInfo"));
        let level = self.ai.difficulty[2];
        for (c, (name, ..)) in SERIES.iter().enumerate() {
            let (p, m) = self.ai.research[c];
            let part = if !self.series_closed(c) && p < 100.0 {
                let (e, r) = research_rate_with(&self.rules.balance.galaxy, m, level, c);
                let days = ((100.0 - p) / f64::from(r)).max(1.0).round_ties_even() as i64;
                self.lines(&format!("{PRE}SBSectionInfoAdd"))
                    .replace("<Count>", &super::number(m))
                    .replace("<Speed>", &super::number(e))
                    .replace("<Day>", &super::number(days))
            } else {
                self.lines(&format!("{PRE}SBSectionInfoEnd"))
            };
            t = t.replace(&format!("<SBAnswerInfo{name}>"), &part);
        }
        t
    }

    /// Строка предмета отдела: `<имя> (<цена> cr)`, у бесполезного серии отдела — ещё «х2»; цена и «х2» синие.
    fn science_row(&self, it: &GearItem, c: usize) -> String {
        let row = format!(
            "{} ({} cr)",
            self.item_name(it),
            super::yellow(&it.price.to_string())
        );
        if rank(it, c) == 5 {
            format!(
                "{row} {}",
                super::yellow(&self.lines(&format!("{PRE}ItemsCool")))
            )
        } else {
            row
        }
    }

    /// Нумерованный список предметов отдела: перевод строки — перед каждой, и перед первой.
    fn science_list(&self, s: &Ship, c: usize) -> String {
        items(s, c)
            .iter()
            .enumerate()
            .map(|(n, &i)| {
                format!(
                    "\r\n{}) {}",
                    n + 1,
                    self.science_row(&s.gear.equipment[i], c)
                )
            })
            .collect()
    }

    /// Письма действующих заданий, защищённые при массовой сдаче.
    fn science_letters(&self, s: &Ship) -> Vec<u32> {
        let names: Vec<_> =
            s.ai.quests
                .iter()
                .filter(|q| q.kind == crate::gov::DELIVERY && !q.done)
                .filter_map(|q| self.rules.quests.letters.get(usize::from(q.number)))
                .map(|l| l.sys_name.as_str())
                .collect();
        s.gear
            .equipment
            .iter()
            .filter(|item| {
                item.kind == 70
                    && names.contains(&item.name.as_str())
                    && !self.ai.scripts.scripts.iter().any(|r| {
                        r.items
                            .iter()
                            .any(|link| link.id != 0 && link.id == item.id)
                    })
            })
            .map(|item| item.id)
            .collect()
    }

    /// Ответы окна отдела `c`: «все ошметки», «всё оборудование», по предмету, «повторно об отделах», «нет».
    fn science_answers(&self, sid: ShipId, c: usize, after: bool) -> Vec<TalkLine> {
        let mut out = Vec::new();
        let Some(s) = self.ships.get(&sid) else {
            return out;
        };
        let eq = &s.gear.equipment;
        let list = items(s, c);
        let mut push = |w: &World, label: String, sec: Sec| {
            out.push(w.section_line(out.len() as u32, &label, Some(sec)));
        };
        let key = |k: &str| self.lines(&format!("{PRE}{k}"));
        let letters = self.science_letters(s);
        if list
            .iter()
            .any(|&i| remains_of(&eq[i], c) && !letters.contains(&eq[i].id))
        {
            let label = key(&format!("PlayerSaleAllUseless{}", SERIES[c].0));
            push(self, label, Sec::ScnGive(c, Give::AllUseless));
        }
        if list
            .iter()
            .filter(|&&i| !matches!(eq[i].kind, 69..=71))
            .count()
            > 1
        {
            push(self, key("PlayerSaleAllEq"), Sec::ScnGive(c, Give::AllEq));
        }
        for &i in &list {
            let label = key("PlayerSale").replace("<ItemName>", &self.science_row(&eq[i], c));
            push(self, label, Sec::ScnGive(c, Give::One(eq[i].id)));
        }
        push(self, key("PlayerSectionChoose"), Sec::Scn(true));
        push(self, key("PlayerSaleNo"), Sec::ScnNo(c, after));
        out
    }

    /// Сдача в отдел `c`: сданное уходит из трюма, материал серии `c` += масса, игроку — деньги.
    /// Возвращает выплату.
    fn science_give(&mut self, sid: ShipId, c: usize, g: Give) -> i64 {
        let Some(s) = self.ships.get(&sid) else {
            return 0;
        };
        let letters = if matches!(g, Give::AllUseless) {
            self.science_letters(s)
        } else {
            Vec::new()
        };
        let s = self.ships.get_mut(&sid).expect("корабль проверен");
        let ids = givable(&s.gear.equipment);
        let take = |it: &GearItem| {
            ids.contains(&it.id)
                && match g {
                    Give::AllUseless => useless_of(it, c) && !letters.contains(&it.id),
                    // Запасной корпус доминаторов тоже уходит, хотя в списке корпусов нет.
                    Give::AllEq => !matches!(it.kind, 69..=71),
                    Give::One(id) => it.id == id && it.kind != crate::speed::HULL,
                }
        };
        let (gone, keep): (Vec<GearItem>, Vec<GearItem>) =
            s.gear.equipment.drain(..).partition(|it| take(it));
        s.gear.equipment = keep;
        let (mut money, mut mass) = (0i64, 0i64);
        for it in &gone {
            let x2 = if useless_of(it, c) {
                self.rules.balance.desk.extra
            } else {
                1
            };
            money += i64::from(it.price) * x2;
            mass += i64::from(it.size.max(0));
        }
        s.ai.money = (i64::from(s.ai.money) + money).clamp(0, i64::from(u32::MAX)) as u32;
        let r = &mut self.ai.research[c].1;
        *r = r.saturating_add(mass.clamp(0, i64::from(u32::MAX)) as u32);
        self.refresh(sid);
        money
    }

    /// Шаги разделов научной базы.
    pub(super) fn science_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        sec: &Sec,
    ) -> Option<StationTalk> {
        let key = |w: &World, k: &str| w.lines(&format!("{PRE}{k}"));
        let cont = self.lines("FormRuins.I_Continue");
        let menu = |w: &World| vec![w.section_line(0, &cont, Some(Sec::Menu))];
        let section = |w: &World, c: usize| key(w, &format!("Section{}", SERIES[c].0));
        let (text, answers): (String, Vec<TalkLine>) = match *sec {
            Sec::Scn(again) => {
                let t = key(self, if again { "SBAnswer2" } else { "SBAnswer" })
                    .replace("<SBSectionInfo>", &self.science_info());
                let have = (self.ships.get(&sid))
                    .is_some_and(|s| dom_hold(&s.gear.equipment).next().is_some());
                let mut a = Vec::new();
                for c in 0..3 {
                    if self.series_closed(c) || self.series_ready(c) {
                        continue;
                    }
                    let label = section(self, c);
                    a.push(self.section_line(
                        a.len() as u32,
                        &label,
                        have.then_some(Sec::ScnSection(c)),
                    ));
                }
                let none = key(self, "SectionNone");
                a.push(self.section_line(a.len() as u32, &none, Some(Sec::ScnNone)));
                (t, a)
            }
            Sec::ScnNone => (key(self, "SBAfterSectionNone"), menu(self)),
            Sec::ScnSection(c) => {
                let s = self.ships.get(&sid)?;
                let t = key(self, "SBSection1")
                    .replace("<SectionName>", &section(self, c))
                    .replace("<Items>", &self.science_list(s, c))
                    .replace("<ItemsCool>", &super::yellow(&key(self, "ItemsCool")));
                (t, self.science_answers(sid, c, false))
            }
            Sec::ScnGive(c, g) => {
                let money = self.science_give(sid, c, g);
                // Игроку — деньги и `Sound.Sell`.
                self.station_sound(sid, "Sound.Sell");
                let s = self.ships.get(&sid)?;
                let mut t = key(self, "SBSection2")
                    .replace("<SectionName>", &section(self, c))
                    .replace("<Count>", &super::number(self.ai.research[c].1))
                    .replace("<Money>", &crate::talk::yellow(&money.to_string()));
                if !items(s, c).is_empty() {
                    let add = key(self, "SBSection2Add")
                        .replace("<Items>", &self.science_list(s, c))
                        .replace("<ItemsCool>", &super::yellow(&key(self, "ItemsCool")));
                    t = format!("{t}\r\n\r\n{add}");
                }
                (t, self.science_answers(sid, c, true))
            }
            Sec::ScnNo(c, after) => {
                let empty = self.ships.get(&sid).is_none_or(|s| items(s, c).is_empty());
                let k = if !after {
                    "SBAfterPlayerSaleNo1"
                } else if empty {
                    "SBSectionEnd"
                } else {
                    "SBAfterPlayerSaleNo2"
                };
                (key(self, k), menu(self))
            }
            Sec::BuyTech(c) => {
                let s = self.ships.get(&sid)?;
                let price = self.tech_price(s, c);
                let t = key(self, &format!("SBBuyTech{}", SERIES[c].0))
                    .replace("<Money>", &crate::talk::yellow(&price.to_string()));
                let ok = key(self, "PlayerBuyTechOk")
                    .replace("<Money>", &crate::talk::yellow(&price.to_string()));
                let act = (i64::from(s.ai.money) >= price).then_some(Sec::BuyTechAt(c, price));
                let no = key(self, "PlayerBuyTechNo");
                (
                    t,
                    vec![
                        self.section_line(0, &ok, act),
                        self.section_line(1, &no, Some(Sec::BuyTechNo)),
                    ],
                )
            }
            Sec::BuyTechOk(c) => return Some(self.section_taken(sid, st, Sec::BuyTech(c))),
            Sec::BuyTechAt(c, offered) => {
                let price = self.tech_price(self.ships.get(&sid)?, c);
                if offered != price {
                    return Some(self.section_taken(sid, st, Sec::BuyTech(c)));
                }
                if !self.tech_offer(sid, c) || i64::from(self.ships[&sid].ai.money) < price {
                    return None;
                }
                if let Some(s) = self.ships.get_mut(&sid) {
                    s.ai.money -= price.clamp(0, i64::from(s.ai.money)) as u32;
                    s.ai.programs[c + 1] = 1;
                }
                self.station_sound(sid, "Sound.Sell");
                (
                    key(self, &format!("SBAfterPlayerBuyTech{}", SERIES[c].0)),
                    menu(self),
                )
            }
            Sec::BuyTechNo => (key(self, "SBAfterPlayerBuyTechNo"), menu(self)),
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
}
