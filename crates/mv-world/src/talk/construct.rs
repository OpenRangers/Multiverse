//! Сборка пирата на базе союзных доминаторов `CB`: предупреждение о «рейтинге» `Д`, обязательные шаги (корпус, двигатель, бак, захват, первое орудие),
//! «готово» с «добавить» (орудие, радар, сканер, дроид, генератор защиты), сборка — новый пират клана у базы и, если
//! позволяет `Д`, напарник игрока.
//!
//! Детали — из трюма игрока (кроме шага корпуса), с его склада на этой базе и из магазина станции. Магазин станции —
//! общий список мира: кто первым собрал, тот и забрал; выбор и сборка проверяют каждую деталь
//! заново. Набор хранится в самих ответах разговора (каждый шаг несёт его копию) — мир до сборки не меняется.
//!
//! Цвет строки предмета: все подстановки — синим 0,50,200, зелёный 0,255,0 из самих текстов
//! данных — 0,130,0. Навыки нового пирата — тренировкой ИИ. Дом — `I[1, n]` генератора
//! звезды базы по обитаемым планетам.
//!
//! Напарник — проверка `MASTER`.
//!
//! Запасной выбор дома: в звезде базы нет обитаемых планет — дом любая планета звезды, нет планет —
//! сборка отменяется.

use super::menu::Sec;
use super::{StationTalk, yellow};
use crate::ai::rng::ShipRng;
use crate::ai::view::View;
use crate::model::*;
use crate::shopdata::{gear_slot, gun_slots};
use crate::speed::{HULL, WEAPON_FIRST, WEAPON_LAST};

/// Откуда деталь: трюм игрока, его склад на этой базе, магазин станции.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Src {
    Hold,
    Storage,
    Shop,
}

/// Деталь сборки: источник и номер предмета.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Part {
    pub src: Src,
    pub id: u32,
}

/// Набор сборки: места видов 42…49 (корпус, бак, двигатель, радар, сканер, дроид, захват, генератор защиты) и пять
/// орудий.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Build {
    pub slots: [Option<Part>; 8],
    pub weapons: [Option<Part>; 5],
}

impl Build {
    fn parts(&self) -> impl Iterator<Item = Part> + '_ {
        self.slots
            .iter()
            .chain(self.weapons.iter())
            .flatten()
            .copied()
    }
}

/// Что выбирается на шаге.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Pick {
    Hull,
    Engine,
    Tank,
    Hook,
    Weapon,
    Radar,
    Scaner,
    Droid,
    DefGen,
}

impl Pick {
    /// Вопрос шага `FormRuins.CB.ConstructPirate.<ключ>`.
    fn key(self) -> &'static str {
        match self {
            Pick::Hull => "PickHull",
            Pick::Engine => "PickEngine",
            Pick::Tank => "PickFuelTanks",
            Pick::Hook => "PickCargoHook",
            Pick::Weapon => "PickWeapon",
            Pick::Radar => "PickRadar",
            Pick::Scaner => "PickScaner",
            Pick::Droid => "PickRepairRobot",
            Pick::DefGen => "PickDefGenerator",
        }
    }

    /// Вид предмета места (орудие — любое 50…68, `None`).
    fn kind(self) -> Option<u8> {
        match self {
            Pick::Hull => Some(HULL),
            Pick::Tank => Some(43),
            Pick::Engine => Some(44),
            Pick::Radar => Some(45),
            Pick::Scaner => Some(46),
            Pick::Droid => Some(47),
            Pick::Hook => Some(48),
            Pick::DefGen => Some(49),
            Pick::Weapon => None,
        }
    }

    fn fits(self, kind: u8) -> bool {
        match self.kind() {
            Some(k) => kind == k,
            None => is_weapon(kind),
        }
    }
}

/// Шаг разговора сборки (ответ меню несёт набор).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Step {
    /// Вход: предупреждение о «рейтинге» или сразу корпус.
    Start,
    /// «Да, и так сойдёт» после предупреждения.
    Warned,
    /// «Добавить …»: список и выбор вида.
    Show(Box<Build>, Pick),
    /// Выбран предмет (`None` — «обойдёмся без этого»).
    Take(Box<Build>, Pick, Option<Part>),
    /// «Собирай!».
    Confirm(Box<Build>),
    /// «Я передумал».
    Cancel,
}

fn is_weapon(kind: u8) -> bool {
    (WEAPON_FIRST..=WEAPON_LAST).contains(&kind)
}

fn blue(s: &str) -> String {
    format!("<color=0,50,200>{s}</color>")
}

/// Зелёный 0,255,0 из текстов данных — в 0,130,0.
fn dark_green(s: &str) -> String {
    s.replace("<color=0,255,0>", "<color=0,130,0>")
}

/// Шаг без пропуска: корпус, двигатель, бак, захват, первое орудие.
fn mandatory(b: &Build, pick: Pick) -> bool {
    match pick {
        Pick::Hull | Pick::Engine | Pick::Tank | Pick::Hook => true,
        Pick::Weapon => b.weapons[0].is_none(),
        _ => false,
    }
}

/// Следующий обязательный шаг (`None` — «готово»): корпус, двигатель, бак, захват, орудие 1.
fn next_pick(b: &Build) -> Option<Pick> {
    [
        (0, Pick::Hull),
        (2, Pick::Engine),
        (1, Pick::Tank),
        (6, Pick::Hook),
    ]
    .into_iter()
    .find(|&(i, _)| b.slots[i].is_none())
    .map(|(_, p)| p)
    .or_else(|| b.weapons[0].is_none().then_some(Pick::Weapon))
}

/// Блок строки характеристик `Stats<блок>` по виду предмета.
fn stats_block(kind: u8) -> &'static str {
    match kind {
        HULL => "Hull",
        43 => "FuelTanks",
        44 => "Engine",
        45 => "Radar",
        46 => "Scaner",
        47 => "RepairRobot",
        48 => "CargoHook",
        49 => "DefGenerator",
        _ => "Weapon",
    }
}

impl World {
    fn cp(&self, n: &str) -> String {
        self.lines(&format!("FormRuins.CB.ConstructPirate.{n}"))
    }

    /// Предмет детали: трюм — не надетый предмет игрока; склад — запись склада игрока на этой станции; магазин —
    /// магазин станции.
    fn part_item(&self, sid: ShipId, st: ShipId, part: Part) -> Option<&GearItem> {
        match part.src {
            Src::Hold => self
                .ships
                .get(&sid)?
                .gear
                .equipment
                .iter()
                .find(|i| i.id == part.id && !i.installed),
            Src::Storage => self
                .stored_items
                .iter()
                .find(|x| {
                    self.store_mates(sid).contains(&x.ship)
                        && x.place_kind != 0
                        && x.place == st
                        && x.item.id == part.id
                })
                .map(|x| &x.item),
            Src::Shop => self.ships.get(&st)?.shop.iter().find(|i| i.id == part.id),
        }
    }

    /// Особый модуль предмета по ссылке.
    fn module_of(&self, m: &ModRef) -> Option<&crate::shopdata::MicroModule> {
        self.rules.shop.module_by(m)
    }

    /// Корпус годится в сборку: не флагманский, хотя бы одно место захвата;
    /// пиратский — владелец раса коалиции (0…4); особый — с особым модулем, который бывает у станций `CB`.
    fn hull_fits(&self, it: &GearItem) -> bool {
        if it.flagship != 0 || it.hull_kind == 10 {
            return false;
        }
        if gear_slot(self, it, 0, 3) != Some(true) {
            return false;
        }
        match it.hull_kind {
            2 => it.owner <= 4,
            9 => it
                .special
                .as_ref()
                .and_then(|m| self.module_of(m))
                .is_some_and(|m| m.ruins.iter().any(|r| r == "CB" || r == "Any")),
            _ => false,
        }
    }

    /// Номера предметов с именованной привязкой к скрипту: безымянная в детали идти не мешает.
    fn script_items(&self) -> Vec<u32> {
        self.ai
            .scripts
            .scripts
            .iter()
            .flat_map(|r| &r.items)
            .filter(|i| i.id != 0 && !i.name.is_empty())
            .map(|i| i.id)
            .collect()
    }

    /// Корпус набора.
    fn build_hull(&self, sid: ShipId, st: ShipId, b: &Build) -> Option<GearItem> {
        b.slots[0].and_then(|p| self.part_item(sid, st, p)).cloned()
    }

    /// Свободное место: вместимость корпуса − размеры всех выбранных деталей и орудий.
    fn build_free(&self, sid: ShipId, st: ShipId, b: &Build) -> i32 {
        let hull = self.build_hull(sid, st, b).map_or(0, |h| h.size);
        let used: i64 = b
            .parts()
            .filter(|p| Some(*p) != b.slots[0])
            .filter_map(|p| self.part_item(sid, st, p))
            .map(|i| i64::from(i.size))
            .sum();
        (i64::from(hull) - used).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    /// Цена выбранного из магазина.
    fn build_cost(&self, sid: ShipId, st: ShipId, b: &Build) -> i64 {
        b.parts()
            .filter(|p| p.src == Src::Shop)
            .filter_map(|p| self.part_item(sid, st, p))
            .map(|i| i64::from(i.price))
            .sum()
    }

    /// Строки выбора шага `pick`: (деталь, предмет, годна — не серая). Трюм (кроме корпуса), склад, магазин; не
    /// скриптовые, нужного вида, ещё не в наборе; корпус — [`World::hull_fits`]. Серая — не хватает места (кроме
    /// корпуса) или денег (только магазин).
    fn build_candidates(
        &self,
        sid: ShipId,
        st: ShipId,
        b: &Build,
        pick: Pick,
    ) -> Vec<(Part, GearItem, bool)> {
        let bound = self.script_items();
        let mut all: Vec<(Part, &GearItem)> = Vec::new();
        if pick != Pick::Hull
            && let Some(s) = self.ships.get(&sid)
        {
            let hull = crate::shipcmd::own_hull(&s.gear.equipment);
            let hold = (s.gear.equipment.iter()).filter(|i| !i.installed && Some(i.id) != hull);
            all.extend(hold.map(|i| {
                (
                    Part {
                        src: Src::Hold,
                        id: i.id,
                    },
                    i,
                )
            }));
        }
        let mates = self.store_mates(sid);
        all.extend(
            self.stored_items
                .iter()
                .filter(|x| mates.contains(&x.ship) && x.place_kind != 0 && x.place == st)
                .map(|x| {
                    (
                        Part {
                            src: Src::Storage,
                            id: x.item.id,
                        },
                        &x.item,
                    )
                }),
        );
        if let Some(base) = self.ships.get(&st) {
            all.extend(base.shop.iter().map(|i| {
                (
                    Part {
                        src: Src::Shop,
                        id: i.id,
                    },
                    i,
                )
            }));
        }
        let free = self.build_free(sid, st, b);
        let spent = self.build_cost(sid, st, b);
        let money = self.ships.get(&sid).map_or(0, |s| i64::from(s.ai.money));
        let taken: Vec<Part> = b.parts().collect();
        all.into_iter()
            .filter(|(p, it)| {
                pick.fits(it.kind)
                    && !bound.contains(&it.id)
                    && !taken.contains(p)
                    && (pick != Pick::Hull || self.hull_fits(it))
            })
            .map(|(p, it)| {
                let room = pick == Pick::Hull || free >= it.size;
                let cash = p.src != Src::Shop || spent + i64::from(it.price) <= money;
                (p, it.clone(), room && cash)
            })
            .collect()
    }

    /// Характеристики предмета `Stats<блок>` по карточке (`card.rs`), у корпуса с серией и у орудия с особым
    /// модулем — ещё `, StatsSeries`.
    fn part_stats(&self, it: &GearItem) -> String {
        let mut t = self.cp(&format!("Stats{}", stats_block(it.kind)));
        let v = View::new(self);
        for s in crate::card::card(&v, it).stats {
            t = t.replace(
                &format!("<{}>", s.label),
                &blue(&(s.value.round_ties_even() as i64).to_string()),
            );
        }
        let series = if it.kind == HULL {
            it.series
                .and_then(|(n, _)| usize::try_from(n).ok())
                .and_then(|n| self.rules.shop.hull_series.get(n))
                .map(|s| self.lines(&format!("HullType.{}.Name", s.lang_key())))
        } else if is_weapon(it.kind) {
            it.special
                .as_ref()
                .and_then(|m| self.module_of(m))
                .map(|m| m.name.clone())
        } else {
            None
        };
        if let Some(n) = series.filter(|n| !n.is_empty()) {
            t.push_str(", ");
            t.push_str(&self.cp("StatsSeries").replace("<SeriesName>", &blue(&n)));
        }
        t
    }

    /// Строка выбора предмета: `InHold` / `InStorage` / `InShop`.
    fn part_line(&self, it: &GearItem, src: Src) -> String {
        let key = match src {
            Src::Hold => "InHold",
            Src::Storage => "InStorage",
            Src::Shop => "InShop",
        };
        let line = self
            .cp(key)
            .replace(
                "<ItemName>",
                &blue(&crate::search::plain(&self.item_name(it))),
            )
            .replace("<Size>", &blue(&it.size.to_string()))
            .replace("<Stats>", &self.part_stats(it))
            .replace("<Cost>", &blue(&it.price.to_string()));
        dark_green(&line)
    }

    /// Список `ItemList`: места 42…49 (короткое имя вида и имя предмета; пусто — `NotInstalled`, нет места у корпуса —
    /// `NotAvailable`) через « - », орудия 1…5 («Пушка N1») так же, имена — без цветовых меток; `<TotalCost>` — цена
    /// выбранного из магазина, `<FreeSpace>` — место.
    fn item_list(&self, sid: ShipId, st: ShipId, b: &Build) -> String {
        let hull = self.build_hull(sid, st, b);
        let has = |v: usize| {
            hull.as_ref()
                .is_some_and(|h| gear_slot(self, h, 0, v).unwrap_or(true))
        };
        let guns = hull.as_ref().map_or(0, |h| gun_slots(self, h, 0)) as usize;
        let name = |p: Option<Part>, present: bool| match p.and_then(|p| self.part_item(sid, st, p))
        {
            Some(it) => crate::search::plain(&self.item_name(it)),
            None if present => self.cp("NotInstalled"),
            None => self.cp("NotAvailable"),
        };
        let mut rows = String::new();
        for (i, kind) in (HULL..=49).enumerate() {
            // Короткое имя: у переименованного — его имя, у предмета доминаторов (кроме корпуса) — `KlingName`.
            let own = b.slots[i].and_then(|p| self.part_item(sid, st, p));
            let short = match own {
                Some(it) if !it.custom_name.is_empty() => crate::search::plain(&it.custom_name),
                _ if kind == HULL => self.lines("Items.Hull.ShortName"),
                _ => {
                    let block = crate::ai::shop::GEAR_BLOCKS[usize::from(kind - 43)];
                    let key = if own.is_some_and(|it| it.owner == 5) {
                        "KlingName"
                    } else {
                        "ShortName"
                    };
                    self.lines(&format!("Items.{block}.{key}"))
                }
            };
            let present = match kind {
                45..=48 => has(usize::from(kind - 45)),
                49 => has(4),
                _ => true,
            };
            rows.push_str(&format!("{short} - {}\r\n", name(b.slots[i], present)));
        }
        for (i, p) in b.weapons.iter().enumerate() {
            rows.push_str(&format!(
                "{}{} - {}\r\n",
                self.cp("weaponN"),
                i + 1,
                name(*p, i < guns)
            ));
        }
        self.cp("ItemList")
            .replace("<ItemList>", &rows)
            .replace("<TotalCost>", &super::number(self.build_cost(sid, st, b)))
            .replace("<FreeSpace>", &super::number(self.build_free(sid, st, b)))
    }

    /// «Рейтинг» `Д` игрока и число его пиратов-напарников.
    fn pirate_room(&self, sid: ShipId) -> (usize, usize) {
        let Some(s) = self.ships.get(&sid) else {
            return (0, 0);
        };
        (
            crate::ship_deal::pirate_cap(self, s, true),
            crate::ship_deal::pirate_mates(self, sid),
        )
    }

    fn cp_talk(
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

    /// Текст и главное меню станции после «Далее».
    fn cp_menu(&self, sid: ShipId, st: ShipId, text: &str) -> StationTalk {
        let cont = self.lines("FormRuins.I_Continue");
        let answers = vec![self.section_line(0, &cont, Some(Sec::Menu))];
        self.cp_talk(sid, st, text, answers)
    }

    /// Выбор предмета шага `pick` с текстом `text`: строки предметов, «обойдёмся» (кроме обязательных шагов), «отказ».
    fn cp_pick(&self, sid: ShipId, st: ShipId, b: &Build, pick: Pick, text: &str) -> StationTalk {
        let mut answers = Vec::new();
        for (part, it, ok) in self.build_candidates(sid, st, b, pick) {
            let act = Sec::Construct(Step::Take(Box::new(b.clone()), pick, Some(part)));
            let line = self.part_line(&it, part.src);
            answers.push(self.section_line(answers.len() as u32, &line, ok.then_some(act)));
        }
        if !mandatory(b, pick) {
            let act = Sec::Construct(Step::Take(Box::new(b.clone()), pick, None));
            answers.push(self.section_line(answers.len() as u32, &self.cp("skip"), Some(act)));
        }
        let cancel = Sec::Construct(Step::Cancel);
        answers.push(self.section_line(answers.len() as u32, &self.cp("cancel"), Some(cancel)));
        self.cp_talk(sid, st, text, answers)
    }

    /// «Готово»: «добавить» оружие (последнее место орудия корпуса пусто), радар, сканер, дроид,
    /// генератор защиты (место у корпуса есть и пусто); «собирай»; «отказ». Текст — `head` и `ReadyCanAddMore` или
    /// `ReadyCanNotAddMore`.
    fn cp_ready(&self, sid: ShipId, st: ShipId, b: &Build, head: &str) -> StationTalk {
        let hull = self.build_hull(sid, st, b);
        let has = |v: usize| {
            hull.as_ref()
                .is_some_and(|h| gear_slot(self, h, 0, v).unwrap_or(true))
        };
        let guns = hull.as_ref().map_or(0, |h| gun_slots(self, h, 0)) as usize;
        let mut adds = Vec::new();
        if guns > 0 && b.weapons.get(guns - 1).is_some_and(Option::is_none) {
            adds.push(("AddWeapon", Pick::Weapon));
        }
        for (key, pick, v, slot) in [
            ("AddRadar", Pick::Radar, 0, 3),
            ("AddScaner", Pick::Scaner, 1, 4),
            ("AddRepairRobot", Pick::Droid, 2, 5),
            ("AddDefGenerator", Pick::DefGen, 4, 7),
        ] {
            if has(v) && b.slots[slot].is_none() {
                adds.push((key, pick));
            }
        }
        let tail = if adds.is_empty() {
            "ReadyCanNotAddMore"
        } else {
            "ReadyCanAddMore"
        };
        let text = format!("{head}\r\n\r\n{}", self.cp(tail));
        let mut answers = Vec::new();
        for (key, pick) in adds {
            let act = Sec::Construct(Step::Show(Box::new(b.clone()), pick));
            answers.push(self.section_line(answers.len() as u32, &self.cp(key), Some(act)));
        }
        let confirm = Sec::Construct(Step::Confirm(Box::new(b.clone())));
        answers.push(self.section_line(answers.len() as u32, &self.cp("confirm"), Some(confirm)));
        let cancel = Sec::Construct(Step::Cancel);
        answers.push(self.section_line(answers.len() as u32, &self.cp("cancel"), Some(cancel)));
        self.cp_talk(sid, st, &text, answers)
    }

    /// Шаг сборки пирата: вход, выбор, «добавить», сборка, отказ. Набор устарел (деталь ушла к другому
    /// игроку, стала серой) — меню станции.
    pub(super) fn construct_step(
        &mut self,
        sid: ShipId,
        st: ShipId,
        step: &Step,
    ) -> Option<StationTalk> {
        if self.ships.get(&sid)?.ai.route_star != 0 {
            return None;
        }
        let empty = Build::default();
        match step {
            Step::Start => {
                let (d, mates) = self.pirate_room(sid);
                if d <= mates {
                    let answers = vec![
                        self.section_line(
                            0,
                            &self.cp("WarningConfirm"),
                            Some(Sec::Construct(Step::Warned)),
                        ),
                        self.section_line(
                            1,
                            &self.cp("cancel"),
                            Some(Sec::Construct(Step::Cancel)),
                        ),
                    ];
                    return Some(self.cp_talk(sid, st, &self.cp("WarningPirateCnt"), answers));
                }
                Some(self.cp_pick(sid, st, &empty, Pick::Hull, &self.cp("PickHull")))
            }
            Step::Warned => Some(self.cp_pick(sid, st, &empty, Pick::Hull, &self.cp("PickHull"))),
            Step::Show(b, pick) => {
                let text = format!(
                    "{}\r\n\r\n{}",
                    self.item_list(sid, st, b),
                    self.cp(pick.key())
                );
                Some(self.cp_pick(sid, st, b, *pick, &text))
            }
            Step::Take(b, pick, part) => {
                let mut b = (**b).clone();
                let head = match part {
                    Some(part) => {
                        let ok = self
                            .build_candidates(sid, st, &b, *pick)
                            .into_iter()
                            .find(|c| c.0 == *part);
                        let Some((_, it, true)) = ok else {
                            return None;
                        };
                        match pick.kind() {
                            Some(k) => b.slots[usize::from(k - HULL)] = Some(*part),
                            None => *b.weapons.iter_mut().find(|w| w.is_none())? = Some(*part),
                        }
                        self.cp("AddedEq")
                            .replace("<PrevItem>", &yellow(&self.item_name(&it)))
                    }
                    None if mandatory(&b, *pick) => return None,
                    None => self.cp("AddedNothing"),
                };
                // Вокруг списка — пустые строки.
                let text = format!("{head}\r\n\r\n{}", self.item_list(sid, st, &b));
                Some(match next_pick(&b) {
                    Some(next) => {
                        let text = format!("{text}\r\n\r\n{}", self.cp(next.key()));
                        self.cp_pick(sid, st, &b, next, &text)
                    }
                    None => self.cp_ready(sid, st, &b, &text),
                })
            }
            Step::Confirm(b) => Some(self.assemble(sid, st, b)),
            Step::Cancel => Some(self.cp_menu(sid, st, &self.cp("Cancelled"))),
        }
    }

    /// Между выбором и согласием скрипт мог изменить деталь или закрепить её за собой.
    fn build_valid(&self, sid: ShipId, st: ShipId, b: &Build) -> bool {
        let bound = self.script_items();
        let mut used = Vec::new();
        if next_pick(b).is_some() || self.build_free(sid, st, b) < 0 {
            return false;
        }
        for (slot, part) in b.slots.iter().chain(&b.weapons).enumerate() {
            let Some(part) = part else { continue };
            let Some(item) = self.part_item(sid, st, *part) else {
                return false;
            };
            if bound.contains(&item.id) || used.contains(&item.id) {
                return false;
            }
            used.push(item.id);
            let fits = if slot < b.slots.len() {
                item.kind == HULL + slot as u8
                    && (slot != 0 || (part.src != Src::Hold && self.hull_fits(item)))
            } else {
                is_weapon(item.kind)
            };
            if !fits {
                return false;
            }
        }
        true
    }

    /// Сборка: деньги − цена из магазина (не ниже 0); детали уходят из трюма, со склада, из магазина
    /// станции на новый корабль; новый пират клана у базы; напарник игрока, если `Д` > числа пиратов-напарников
    /// (месяцы `м(С)` по сумме цен деталей и богатству пирата, отношение 100); отношение пирата к игроку +100.
    fn assemble(&mut self, sid: ShipId, st: ShipId, b: &Build) -> StationTalk {
        let parts: Vec<Part> = b.parts().collect();
        let complete = self.build_valid(sid, st, b);
        let Some(star) = self.ships.get(&st).map(|x| x.star) else {
            return self.station_build(sid, st, None);
        };
        let planets: Vec<PlanetId> = self
            .stars
            .get(&star)
            .map_or(Vec::new(), |s| s.planets.clone());
        let live: Vec<PlanetId> = planets
            .iter()
            .copied()
            .filter(|p| self.planets.get(p).is_some_and(Planet::has_market))
            .collect();
        let homes = if live.is_empty() { planets } else { live };
        // Общая казна могла уйти между вопросом и согласием — тогда меню, а не сборка дешевле цены.
        let poor = (self.ships.get(&sid))
            .is_none_or(|s| i64::from(s.ai.money) < self.build_cost(sid, st, b));
        if !complete || homes.is_empty() || poor {
            return self.station_build(sid, st, None);
        }
        // Дом — `Si[1, n]` генератора звезды базы.
        let home = {
            let s = self.stars.get_mut(&star).expect("звезда базы");
            let mut g = ShipRng(s.rng);
            let i = g.int(1, homes.len() as i32);
            s.rng = g.0;
            homes[(i.max(1) - 1) as usize]
        };
        let cost = self.build_cost(sid, st, b);
        let (d, mates) = self.pirate_room(sid);
        let mut items = Vec::new();
        let mut storage = false;
        for p in &parts {
            let it = match p.src {
                Src::Hold => self.ships.get_mut(&sid).and_then(|s| {
                    let at = s
                        .gear
                        .equipment
                        .iter()
                        .position(|i| i.id == p.id && !i.installed)?;
                    Some(s.gear.equipment.remove(at))
                }),
                Src::Storage => {
                    storage = true;
                    let mates = self.store_mates(sid);
                    let at = self.stored_items.iter().position(|x| {
                        mates.contains(&x.ship)
                            && x.place_kind != 0
                            && x.place == st
                            && x.item.id == p.id
                    });
                    at.map(|at| self.stored_items.remove(at).item)
                }
                Src::Shop => self.ships.get_mut(&st).and_then(|x| {
                    let at = x.shop.iter().position(|i| i.id == p.id)?;
                    Some(x.shop.remove(at))
                }),
            };
            items.extend(it);
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.money = (i64::from(s.ai.money) - cost).max(0) as u32;
        }
        // `Sound.Sell`, если цена > 0.
        if cost > 0 {
            self.station_sound(sid, "Sound.Sell");
        }
        // Отданное за постройку показателей не пересчитывает.
        self.keep_measures = true;
        if storage {
            self.rebuild_storage(sid);
        }
        let hull_owner = items.iter().find(|i| i.kind == HULL).map_or(7, |h| h.owner);
        let race = if hull_owner <= 4 {
            i32::from(hull_owner)
        } else {
            self.planets.get(&home).map_or(0, |p| p.race)
        };
        let sum: f64 = items.iter().map(|i| f64::from(i.price)).sum();
        let Some(pid) = self.assembled_pirate(st, home, race, items) else {
            return self.station_build(sid, st, None);
        };
        self.bump_relation(pid, sid, 100);
        let mut months = None;
        if d > mates {
            let w = crate::ai::items::current_wealth(&self.ships[&pid]);
            let m = crate::ship_deal::hire_months(self, sum, w, 100.0);
            if let Some(s) = self.ships.get_mut(&pid) {
                s.ai.partner = sid;
                s.ai.partner_days = self.rules.balance.contract.month * m;
            }
            if let Some(i) = self.ships.get_mut(&sid)
                && !i.ai.pirate_partners.contains(&pid)
            {
                i.ai.pirate_partners.push(pid);
            }
            months = Some(m);
            self.ach_master(sid);
        }
        let name = yellow(&self.ships[&pid].name);
        self.script_log.push(format!(
            "сборка пирата: игрок {sid}, база {st}, пират {pid}, магазин {cost} cr, напарник {months:?}"
        ));
        let text = match months {
            Some(m) => self
                .cp("CompletionText")
                .replace("<FullName>", &name)
                .replace("<CntMonth>", &super::number(m)),
            None => self
                .cp("CompletionTextNotPartner")
                .replace("<FullName>", &name),
        };
        self.cp_menu(sid, st, &text)
    }
}
