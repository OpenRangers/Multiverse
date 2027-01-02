//! Разделы обычного меню станции: строки разделов по виду станции, подписи —
//! `FormRuins.<вид>.<раздел>.PlayerSend` из `Lang.dat`; серые строки — разделы, недоступные по условию (деньги,
//! положение базы). Шаги разделов — в модулях `talk/*` по видам станций; здесь — справки, сдача узлов, ход войны,
//! «следующее звание» и история войны научной базы. Места рейтинга пересчитываются при приветствии центра.

use super::{Act, StationTalk, TalkLine};
use crate::model::*;

/// Раздел меню станции и шаги его разговора.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Sec {
    /// Справка: тексты `FormRuins.<вид>.<раздел>.<вид>Answer…`; есть `…AnswerAdd…` — вторая страница после «Далее».
    Info(String),
    /// Вторая страница справки (`…AnswerAdd…`).
    InfoAdd(String),
    /// Ремонт: вопрос, цена, согласие, отказ.
    RepairAsk,
    RepairCost,
    RepairYes,
    RepairNo,
    /// Сдать узлы.
    SaleNod,
    /// Медобследование.
    Exam,
    /// Медцентр: лечение болезни 1…12, «всё сразу», «нет», «выйти»; стимуляторы — список, покупка
    /// 13…24, «нет».
    ExamCure(usize),
    ExamCureAll,
    ExamNo,
    ExamExit,
    Stims,
    StimBuy(usize),
    StimNo,
    /// Модуль за узлы (`talk/nodes.rs`): предложения, «беру» уровень 0…2, «нет».
    TakeNod,
    TakeNodYes(usize),
    TakeNodNo,
    /// Модули → узлы: список, «сдать» предмет (id), «нет».
    GiveNod,
    GiveNodYes(u32),
    GiveNodNo,
    /// Бизнес-центр (`talk/bank.rs`): кредит — предложение, вариант 0…2, «нет», вернуть; вклад — предложение, сумма
    /// 0…2, «нет», забрать.
    TakeDebt,
    TakeDebtYes(usize),
    TakeDebtNo,
    RetDebt,
    Deposit,
    DepositYes(usize),
    DepositNo,
    RetDeposit,
    /// Бизнес-центр: страхование жизни — предложение, «что такое компенсация?», «приобрести», «обойдусь».
    Policy,
    PolicyAsk,
    PolicyYes,
    PolicyNo,
    /// Бизнес-центр: инвестиции — список проектов, заказ проекта 0…10, «нет».
    Invest,
    /// Заказ по виду — из разговоров прежних сохранений; новые — [`Sec::InvestFor`].
    InvestYes(usize),
    InvestNo,
    /// Бизнес-центр: анализ рынка — цены, заказ ближнего (`true`) или дальнего, «нет».
    Trade,
    TradeGo(bool),
    TradeNo,
    /// Заказ анализа по названной цене; [`Sec::TradeGo`] без цены — из разговоров прежних сохранений.
    TradeBuy(bool, i64),
    /// Вклад на названную сумму; [`Sec::DepositYes`] по номеру — из разговоров прежних сохранений.
    DepositSum(i64),
    /// Военная база: «Когда я получу звание».
    NextRank,
    /// Военная база: программы-награды — список, «загрузить».
    WbProg,
    WbProgOk,
    /// Военная база: «лететь к врагу» — в камеру, «поехали» / «нет», по прилёте «встать» (звезда, откуда летели); «задать вопросы» — меню базы.
    Fly,
    FlyAsk,
    FlyChamber,
    FlyGo,
    FlyNo,
    FlyUp(StarId),
    /// Пиратская база: хамелеон — цены серий, заряд серии 0…2, «нет».
    Cham,
    ChamBuy(usize),
    ChamNo,
    /// Пиратская база: программы за узлы — список, покупка программы 0…6, «нет».
    Program,
    ProgramYes(usize),
    ProgramNo,
    /// Пиратская база: смена подданства — цены, «да» (экран выбора лица), «нет».
    Nation,
    NationOk,
    NationNo,
    /// Пиратская база: переход на сторону клана и обратно — цена, «да», «нет».
    Side,
    SideOk,
    SideNo,
    /// Пиратская база: субкрэк — рассказ, продолжение, покупка (за половину — `true`), отказ.
    Sub,
    SubMore,
    SubBuy(bool),
    SubNo,
    /// Пиратская база: «Мне нужны ноды» — предложение или «запаса нет», покупка, отказ.
    Nod,
    NodBuy,
    NodAt(i32, i64),
    NodNo,
    /// Пиратская, военная, научная база с действующей особой услугой: уникальный корабль — условия и цена, «покупаю»,
    /// «отказываюсь».
    Special,
    SpecialBuy,
    SpecialNo,
    /// Любая станция: модернизация — предложение, взнос, «нет».
    Modern,
    ModernYes,
    ModernNo,
    /// Военная база: ход войны и военная операция — предложение, «да», «нет».
    War,
    WarOp,
    WarOpYes,
    WarOpNo,
    /// Научная база: зонды — предложение, инструктаж, «плачу», «в другой раз».
    Probe,
    ProbeInfo,
    ProbeYes,
    ProbeNo,
    /// Научная база: отделы (повторно — `true`), «нет материалов», отдел
    /// серии, сдача в отдел, «нет» (после сдачи — `true`); технология против серии — предложение, «плачу», «в другой раз».
    Scn(bool),
    ScnNone,
    ScnSection(usize),
    ScnGive(usize, super::science::Give),
    ScnNo(usize, bool),
    BuyTech(usize),
    BuyTechOk(usize),
    BuyTechAt(usize, i64),
    BuyTechNo,
    /// База `CB`: пиратская лицензия — предложение, «да», «нет».
    License,
    LicenseYes,
    LicenseNo,
    /// База `CB`: перелёт «по очереди» — предложение, выбор звезды, «валяй», отказы, отмена полёта.
    Shuffle,
    ShufflePick(StarId),
    ShuffleYes(StarId),
    ShuffleRefuse,
    ShuffleNoConfirm,
    ShuffleCancel,
    ShuffleCancelYes,
    ShuffleCancelNo,
    /// База `CB`: сборка пирата — шаги.
    Construct(super::construct::Step),
    /// База `CB`: улучшение предмета — шаги.
    Imp(super::improve::Imp),
    /// Военные планы базы `CB`.
    Plans(super::plans::Plans),
    /// Научная база: история войны с клисанами — страница 0…4.
    History(u8),
    /// Назад в меню станции.
    Menu,
    /// Ангар станции: «в ангар» военной базы под доминаторами, баз `CB` в перелёте и после переноса.
    Hangar,
    /// Заказ показанного проекта: звезда, планета и цена — как в строке.
    InvestFor(super::invest::Project),
}

/// Сутки игры, пока научная база рассказывает историю войны.
fn history_open(cfg: &crate::balance::Balance, day: u32) -> bool {
    i64::from(day) - 300 < cfg.desk.history
}

/// Разделы вида станции: (раздел `Lang.dat`, что делает; `None` — пока недоступно) в порядке меню.
fn sections(kind: &str) -> Vec<(&'static str, Option<Sec>)> {
    let mut v = kind_sections(kind);
    // Особая услуга — после встроенных строк вида, перед модернизацией.
    if matches!(kind, "PB" | "WB" | "SB") {
        v.push(("SpecialShip", Some(Sec::Special)));
    }
    // У любой станции последней — модернизация.
    if !v.is_empty() {
        v.push(("Modern", Some(Sec::Modern)));
    }
    v
}

/// Встроенные строки вида станции.
fn kind_sections(kind: &str) -> Vec<(&'static str, Option<Sec>)> {
    let info = |k: &str| Some(Sec::Info(k.to_string()));
    match kind {
        "RC" => vec![
            ("SaleNod", Some(Sec::SaleNod)),
            ("TakeNod", Some(Sec::TakeNod)),
            ("GiveNod", Some(Sec::GiveNod)),
            ("AboutNod", info("AboutNod")),
            ("PirateClan", info("PirateClan")),
            ("Rating", info("Rating")),
            ("BestRanger", info("BestRanger")),
        ],
        "SB" => vec![
            ("Improvement", Some(Sec::Imp(super::improve::Imp::Ask))),
            ("Repair", Some(Sec::RepairAsk)),
            ("Satellite", Some(Sec::Probe)),
            ("Scn", Some(Sec::Scn(false))),
            ("BuyTechBlazer", Some(Sec::BuyTech(0))),
            ("BuyTechKeller", Some(Sec::BuyTech(1))),
            ("BuyTechTerron", Some(Sec::BuyTech(2))),
            ("History", Some(Sec::History(0))),
        ],
        "WB" => vec![
            ("WarWithKlingAndPirates", Some(Sec::War)),
            ("NextRank", Some(Sec::NextRank)),
            ("Repair", Some(Sec::RepairAsk)),
            ("WarOperation", Some(Sec::WarOp)),
            ("FlyToEnemy", Some(Sec::Fly)),
            ("Programms", Some(Sec::WbProg)),
        ],
        "PB" => vec![
            ("ChangeNationality", Some(Sec::Nation)),
            ("ChangeSide", Some(Sec::Side)),
            ("Program", Some(Sec::Program)),
            ("Nod", Some(Sec::Nod)),
            ("Repair", Some(Sec::RepairAsk)),
            ("Chameleon", Some(Sec::Cham)),
            ("SabCrack", Some(Sec::Sub)),
        ],
        "BK" => vec![
            ("TakeDebt", Some(Sec::TakeDebt)),
            ("RetDebt", Some(Sec::RetDebt)),
            ("Deposit", Some(Sec::Deposit)),
            ("RetDeposit", Some(Sec::RetDeposit)),
            ("Investment", Some(Sec::Invest)),
            ("Trade", Some(Sec::Trade)),
            ("Policy", Some(Sec::Policy)),
        ],
        "MC" => vec![
            ("Illnes", Some(Sec::Exam)),
            ("Stimulants", Some(Sec::Stims)),
        ],
        "CB" => vec![
            ("PirateLicense", Some(Sec::License)),
            (
                "ConstructPirate",
                Some(Sec::Construct(super::construct::Step::Start)),
            ),
            ("Improvement", Some(Sec::Imp(super::improve::Imp::Ask))),
            ("ShuffleTeleport", Some(Sec::Shuffle)),
            ("WarPlans", Some(Sec::Plans(super::plans::Plans::Overview))),
        ],
        _ => Vec::new(),
    }
}

/// Узлы в трюме — сумма весов предметов «протоплазма».
/// Текст по ключу или склейка частей `ключ:0`, `ключ:1`… через `\r\n` (каждая — `prep_text`); `None` — нет
/// ни того, ни другого.
fn join_parts(texts: &std::collections::BTreeMap<String, String>, key: &str) -> Option<String> {
    if let Some(t) = texts.get(key) {
        return Some(super::prep_text(t));
    }
    let parts: Vec<String> = (0..64)
        .map_while(|i| texts.get(&format!("{key}:{i}")))
        .map(|t| super::prep_text(t))
        .collect();
    (!parts.is_empty()).then(|| parts.join("\r\n"))
}

pub(super) fn cargo_nodes(s: &Ship) -> i32 {
    s.gear
        .equipment
        .iter()
        .filter(|i| i.kind == 69)
        .map(|i| i.size.max(0))
        .sum()
}

/// Запись склада места `(0, планета)` или `(1, станция)`, общего для кораблей `mates` (склад партии).
fn stored_at(x: &StoredItem, mates: &[ShipId], place: (u8, u32)) -> bool {
    mates.contains(&x.ship) && (x.place_kind == 0) == (place.0 == 0) && x.place == place.1
}

/// Отрезать от стопки протоплазмы `it` до `n` узлов: вес и цена — пропорционально остатку.
fn cut_nodes(it: &mut GearItem, n: &mut i64) {
    let size = i64::from(it.size.max(0));
    let take = (*n).min(size);
    if take <= 0 {
        return;
    }
    let left = size - take;
    it.price = (f64::from(it.price) * left as f64 / size as f64).round_ties_even() as i32;
    it.size = left as i32;
    *n -= take;
}

impl World {
    /// Узлы для оплаты услуг места: вес
    /// протоплазмы (вид 69) в трюме игрока и на его складе у этого места — `(0, планета)` или `(1, станция)`.
    pub(crate) fn service_nodes(&self, sid: ShipId, place: (u8, u32)) -> i64 {
        self.service_nodes_of(sid, sid, place)
    }

    /// То же, но трюм — корабля `ship`: на экране другого корабля трюм его, а склад — игрока `sid`.
    pub(crate) fn service_nodes_of(&self, ship: ShipId, sid: ShipId, place: (u8, u32)) -> i64 {
        let hold = self
            .ships
            .get(&ship)
            .map_or(0, |s| i64::from(cargo_nodes(s)));
        let mates = self.store_mates(sid);
        let stored: i64 = self
            .stored_items
            .iter()
            .filter(|x| stored_at(x, &mates, place) && x.item.kind == 69)
            .map(|x| i64::from(x.item.size.max(0)))
            .sum();
        hold + stored
    }

    /// Списать `n` узлов за услугу места `place`: стопки протоплазмы трюма с конца списка (частичная — вес и
    /// цена пропорционально), потом склад игрока у этого места.
    pub(crate) fn spend_service_nodes(&mut self, sid: ShipId, place: (u8, u32), n: i64) {
        self.spend_service_nodes_of(sid, sid, place, n);
    }

    /// То же из трюма корабля `ship` ([`World::service_nodes_of`]).
    pub(crate) fn spend_service_nodes_of(
        &mut self,
        ship: ShipId,
        sid: ShipId,
        place: (u8, u32),
        mut n: i64,
    ) {
        if let Some(s) = self.ships.get_mut(&ship) {
            for it in s.gear.equipment.iter_mut().rev().filter(|i| i.kind == 69) {
                cut_nodes(it, &mut n);
            }
            s.gear.equipment.retain(|i| i.kind != 69 || i.size > 0);
        }
        if n <= 0 {
            return;
        }
        let mates = self.store_mates(sid);
        let here = |x: &StoredItem| stored_at(x, &mates, place) && x.item.kind == 69;
        for x in self.stored_items.iter_mut().rev().filter(|x| here(x)) {
            cut_nodes(&mut x.item, &mut n);
        }
        self.stored_items.retain(|x| !here(x) || x.item.size > 0);
        self.rebuild_storage(sid);
    }
}

impl World {
    /// Текст `Lang.dat` по ключу или его частям `ключ:0`, `ключ:1`… через перевод строки; нет — пусто.
    pub(crate) fn lines(&self, key: &str) -> String {
        self.lines_opt(key).unwrap_or_default()
    }

    /// Как [`World::lines`], но `None`, если нет ни ключа, ни частей `ключ:0`….
    pub(crate) fn lines_opt(&self, key: &str) -> Option<String> {
        join_parts(&self.ai.texts, key)
    }

    /// Подстановки станции: `<Player>` — имя корабля игрока, `<вид>` — имя станции, `<BaseNod>` — нод-счёт.
    pub(super) fn fill(&self, sid: ShipId, st: ShipId, text: &str) -> String {
        let kind = self.station_kind(st);
        let ship = self.ships.get(&sid);
        let name = |id: ShipId| {
            self.ships
                .get(&id)
                .map(|s| s.name.clone())
                .unwrap_or_default()
        };
        text.replace("<Player>", &super::yellow(&name(sid)))
            .replace(&format!("<{kind}>"), &super::yellow(&name(st)))
            .replace(
                "<BaseNod>",
                &super::yellow(&ship.map_or(0, |s| s.ai.base_nodes).to_string()),
            )
            .replace("<Count>", &super::number(ship.map_or(0, cargo_nodes)))
    }

    pub(super) fn section_line(&self, id: u32, label: &str, sec: Option<Sec>) -> TalkLine {
        TalkLine {
            id,
            text: format!("- {label}"),
            blocked: sec.is_none(),
            act: sec.map_or(Act::TakeOff, Act::Section),
        }
    }

    /// Строки разделов меню станции: с подписью в `Lang.dat`; «сдать узлы» — только с узлами на корабле.
    pub(super) fn section_lines(&self, sid: ShipId, st: ShipId) -> Vec<TalkLine> {
        let kind = self.station_kind(st);
        let nodes = self.ships.get(&sid).map_or(0, cargo_nodes);
        let mut out = Vec::new();
        let mut list = sections(kind);
        // Общий хвост любой станции — особая услуга и модернизация.
        let tail = |v: &mut Vec<(&'static str, Option<Sec>)>| {
            v.retain(|(_, a)| matches!(a, Some(Sec::Special | Sec::Modern)));
        };
        // База `CB` при назначенной звезде перелёта: вместо своих строк — «в ангар» (взлёт оттуда — уход в
        // перелёт) и «отменить».
        if kind == "CB" && self.ships.get(&sid).is_some_and(|s| s.ai.route_star != 0) {
            let k = |n: &str| self.lines(&format!("FormRuins.CB.ShuffleTeleport.{n}"));
            out.push(self.section_line(0, &k("ToHangar"), Some(Sec::Hangar)));
            out.push(self.section_line(1, &k("CancelFly"), Some(Sec::ShuffleCancel)));
            tail(&mut list);
        }
        if kind == "WB" {
            if self.wb_under_dominators(st) {
                // В звезде под доминаторами вместо строк базы — «в ангар».
                let to = self.lines("FormRuins.WB.FlyToEnemy.PlayerHangar");
                out.push(self.section_line(0, &to, Some(Sec::Hangar)));
                tail(&mut list);
            } else if self.ships.get(&sid).is_some_and(|s| s.owner == 7) {
                // Пирату клана — только ремонт, программы-награды и общий хвост.
                list.retain(|(_, a)| {
                    !matches!(a, Some(Sec::War | Sec::NextRank | Sec::WarOp | Sec::Fly))
                });
            }
        }
        for (sec, act) in list {
            if sec == "PirateClan" && self.ai.boss_turns.get(12).copied().unwrap_or(0) != 0 {
                continue;
            }
            if act == Some(Sec::SaleNod) && nodes == 0 {
                continue;
            }
            if act == Some(Sec::Special) && !self.special_active(st) {
                continue;
            }
            // «Мне нужны ноды» — только при правиле «узлы у пиратов».
            if act == Some(Sec::Nod) && !self.rule_on(31) {
                continue;
            }
            // «Лететь к врагу» — пока у базы цель полёта в другой звезде.
            if act == Some(Sec::Fly) && self.wb_fly_target(st).is_none() {
                continue;
            }
            // Переход в клан или обратно: подпись по стороне игрока, нет условия — нет строки.
            let side = (act == Some(Sec::Side)).then(|| self.side_line(sid));
            if side == Some(None) {
                continue;
            }
            // Субкрэк: только когда доступен; серый, если денег меньше цены.
            let sub = act == Some(Sec::Sub);
            if sub && !self.subcrack_open(sid) {
                continue;
            }
            let act = if sub {
                let money = self.ships.get(&sid).map_or(0, |s| i64::from(s.ai.money));
                act.filter(|_| money >= self.subcrack_price())
            } else {
                act
            };
            // Лицензия `CB`: «приобрести» без лицензии, «продлить» при 1…304 тиках, при 305…365 — нет.
            let ticks = self
                .ships
                .get(&sid)
                .map_or(0, |s| s.ai.policies[crate::aidata::LICENSE_TICKS]);
            let license = (act == Some(Sec::License)).then(|| {
                super::cb::license_label(ticks, self.rules.balance.station_service.renewal)
            });
            if license == Some(None) {
                continue;
            }
            // Научная база: «помочь исследованиям» и «купить технологию» — по состоянию исследований.
            if act == Some(Sec::Scn(false)) && !self.science_open() {
                continue;
            }
            if act == Some(Sec::History(0)) && !history_open(&self.rules.balance, self.day) {
                continue;
            }
            if let Some(Sec::BuyTech(c)) = &act
                && !self.tech_offer(sid, *c)
            {
                continue;
            }
            // Военные планы `CB`: нет при пиратской победе вида 3; серые, если база не дома или в гипере.
            let act = match act {
                Some(Sec::Plans(w)) => match self.plans_line(st) {
                    None => continue,
                    Some(ok) => ok.then_some(Sec::Plans(w)),
                },
                a => a,
            };
            // «Когда я получу звание» — до 6-го звания.
            let rank = self.ships.get(&sid).map_or(0, |s| s.ai.rank);
            if act == Some(Sec::NextRank) && rank >= 6 {
                continue;
            }
            // «Получить боевые программы» — пока запас программ-наград не пуст.
            if act == Some(Sec::WbProg) && !self.wb_prog_any(sid) {
                continue;
            }
            // Бизнес-центр: «взять» или «вернуть» кредит, «открыть» или «снять» вклад — по банку игрока.
            let bank = self.ships.get(&sid).map(|s| s.ai.bank).unwrap_or_default();
            let money = self.ships.get(&sid).map_or(0, |s| i64::from(s.ai.money));
            let policy = self
                .ships
                .get(&sid)
                .map_or(0, |s| s.ai.policies[crate::aidata::POLICY_MED]);
            // Блок «вклад, инвестиции, торговля, медстраховка» — только при просрочках < 3.
            if bank.overdue >= self.rules.balance.banking.overdue
                && matches!(
                    sec,
                    "Deposit" | "RetDeposit" | "Investment" | "Trade" | "Policy"
                )
            {
                continue;
            }
            let (skip, amount, act) = match act {
                Some(Sec::TakeDebt) => (bank.debt > 0, 0, act),
                Some(Sec::RetDebt) => {
                    let d = i64::from(bank.debt);
                    (bank.debt == 0, d, act.filter(|_| d < money))
                }
                Some(Sec::Deposit) => (bank.deposit > 0, 0, act),
                // Страхование — только без полиса.
                Some(Sec::Policy) => (policy > 0, 0, act),
                // «Снять» — с 31-го дня после вклада; долг и бой строку не гасят.
                Some(Sec::RetDeposit) => (
                    bank.deposit == 0,
                    super::bank::deposit_accrued(&bank),
                    act.filter(|_| {
                        i64::from(self.day) - i64::from(bank.deposit_day)
                            > self.rules.balance.desk.deposit
                    }),
                ),
                _ => (false, 0, act),
            };
            if skip {
                continue;
            }
            // Подпись: `PlayerSend`, иначе `PlayerAsk`, иначе ключ раздела (`ChangeNationality.ChangeNationality`),
            // у модернизации — общая `GN.Modern.PlayerAsk`.
            let label = [
                // Технология против серии — `FormRuins.SB.Scn.PlayerBuyTech<Серия>`.
                if sec.starts_with("BuyTech") {
                    format!("FormRuins.{kind}.Scn.Player{sec}")
                } else {
                    String::new()
                },
                // Лицензия `CB` — `PlayerSend` или `PlayerSendProlongate`.
                if let Some(Some(l)) = license {
                    format!("FormRuins.{kind}.{sec}.{l}")
                } else {
                    String::new()
                },
                if let Some(Some(l)) = side {
                    format!("FormRuins.{kind}.{sec}.{l}")
                } else if sub {
                    format!("FormRuins.{kind}.{sec}.PlayerInfo")
                } else {
                    String::new()
                },
                // Особая услуга — `FormRuins.<вид>.SpecialShip.Ask`.
                if act == Some(Sec::Special) {
                    format!("FormRuins.{kind}.{sec}.Ask")
                } else {
                    String::new()
                },
                // История войны научной базы — `FormRuinsSB.History.PlayerOk`.
                if act == Some(Sec::History(0)) {
                    "FormRuinsSB.History.PlayerOk".to_string()
                } else {
                    String::new()
                },
                format!("FormRuins.{kind}.{sec}.PlayerSend"),
                format!("FormRuins.{kind}.{sec}.PlayerAsk"),
                format!("FormRuins.{kind}.{sec}.{sec}"),
                format!("FormRuins.GN.{sec}.PlayerAsk"),
            ]
            .iter()
            .map(|k| self.lines(k))
            .find(|l| !l.is_empty())
            .unwrap_or_default();
            if label.is_empty() {
                continue;
            }
            let label = self
                .wb_fly_fill(st, &self.fill(sid, st, &label))
                // Сумма в ответе — жёлтым кодом, на экране синим.
                .replace("<Money>", &super::yellow(&amount.to_string()))
                .replace("<NextRank>", &self.rank_name(rank + 1));
            out.push(self.section_line(out.len() as u32, &label, act));
        }
        out
    }

    /// Шаг раздела `sec`: новый разговор (меню — `None`, его строит вызывающий).
    pub(crate) fn section(&mut self, sid: ShipId, st: ShipId, sec: Sec) -> Option<StationTalk> {
        let kind = self.station_kind(st);
        let next = |w: &World, label: &str, sec: Sec| w.section_line(0, label, Some(sec));
        let cont = self.lines("FormRuins.I_Continue");
        let (text, answers) = match sec {
            Sec::Menu => return None,
            Sec::Hangar => {
                return Some(StationTalk {
                    station: st,
                    exit: Some("hangar".into()),
                    ..StationTalk::default()
                });
            }
            Sec::Info(name) => {
                // «Об узлах» — две страницы.
                let pre = format!("FormRuins.{kind}.{name}.{kind}Answer");
                let after = if self.lines(&format!("{pre}Add")).is_empty() {
                    Sec::Menu
                } else {
                    Sec::InfoAdd(name)
                };
                let t = self.lines(&pre).replace("<Percent>", &super::number(30));
                (t, vec![next(self, &cont, after)])
            }
            Sec::InfoAdd(name) => {
                let t = self
                    .lines(&format!("FormRuins.{kind}.{name}.{kind}AnswerAdd"))
                    .replace("<Percent>", &super::number(30));
                (t, vec![next(self, &cont, Sec::Menu)])
            }
            Sec::SaleNod => {
                let mut sold = 0;
                if let Some(s) = self.ships.get_mut(&sid) {
                    sold = cargo_nodes(s);
                    s.gear.equipment.retain(|i| i.kind != 69);
                    s.ai.base_nodes += sold;
                    let add = sold.clamp(0, i32::from(u16::MAX)) as u16;
                    s.ai.nodes = s.ai.nodes.saturating_add(add);
                    s.ai.exp += i64::from(sold);
                    s.ai.free_exp += i64::from(sold);
                }
                self.recount_rating();
                self.ach_nodes(sid);
                self.station_sound(sid, "Sound.Sell");
                let t = self
                    .lines(&format!("FormRuins.{kind}.SaleNod.{kind}Answer"))
                    .replace("<Count>", &super::number(sold));
                (t, vec![next(self, &cont, Sec::Menu)])
            }
            // История войны: страницы `SBOk`, `SBOk1`…`SBOk4`; на 0…3 — `FormRuinsSB.Continue`, после 4-й — меню.
            Sec::History(n) => {
                let key = match n {
                    0 => "FormRuinsSB.History.SBOk".to_string(),
                    n => format!("FormRuinsSB.History.SBOk{n}"),
                };
                let t = self.fill(sid, st, &self.lines(&key));
                let after = if n < 4 {
                    (self.lines("FormRuinsSB.Continue"), Sec::History(n + 1))
                } else {
                    (cont.clone(), Sec::Menu)
                };
                (t, vec![next(self, &after.0, after.1)])
            }
            Sec::War => (self.war_report(sid), vec![next(self, &cont, Sec::Menu)]),
            Sec::NextRank => (self.next_rank_text(sid), vec![next(self, &cont, Sec::Menu)]),
            s @ (Sec::WarOp | Sec::WarOpYes | Sec::WarOpNo) => {
                return self.war_op_step(sid, st, &s);
            }
            s @ (Sec::WbProg | Sec::WbProgOk) => return self.wb_prog_step(sid, st, &s),
            s @ (Sec::Fly
            | Sec::FlyAsk
            | Sec::FlyChamber
            | Sec::FlyGo
            | Sec::FlyNo
            | Sec::FlyUp(_)) => {
                return self.wb_fly_step(sid, st, &s);
            }
            s @ (Sec::Cham | Sec::ChamBuy(_) | Sec::ChamNo) => {
                return self.chameleon_step(sid, st, &s);
            }
            s @ (Sec::Program | Sec::ProgramYes(_) | Sec::ProgramNo) => {
                return self.program_step(sid, st, &s);
            }
            s @ (Sec::Modern | Sec::ModernYes | Sec::ModernNo) => {
                return self.modern_step(sid, st, &s);
            }
            s @ (Sec::Special | Sec::SpecialBuy | Sec::SpecialNo) => {
                return self.special_step(sid, st, &s);
            }
            s @ (Sec::License | Sec::LicenseYes | Sec::LicenseNo) => {
                return self.license_step(sid, st, &s);
            }
            s @ (Sec::Shuffle
            | Sec::ShufflePick(_)
            | Sec::ShuffleYes(_)
            | Sec::ShuffleRefuse
            | Sec::ShuffleNoConfirm
            | Sec::ShuffleCancel
            | Sec::ShuffleCancelYes
            | Sec::ShuffleCancelNo) => {
                return self.shuffle_step(sid, st, &s);
            }
            Sec::Construct(step) => return self.construct_step(sid, st, &step),
            Sec::Plans(step) => return self.plans_step(sid, st, &step),
            Sec::Imp(step) => return self.improve_step(sid, st, &step),
            s @ (Sec::Probe | Sec::ProbeInfo | Sec::ProbeYes | Sec::ProbeNo) => {
                return self.probe_step(sid, st, &s);
            }
            s @ (Sec::Nation | Sec::NationOk | Sec::NationNo) => {
                return self.nation_step(sid, st, &s);
            }
            s @ (Sec::Side | Sec::SideOk | Sec::SideNo) => {
                return self.side_step(sid, st, &s);
            }
            s @ (Sec::Sub | Sec::SubMore | Sec::SubBuy(_) | Sec::SubNo) => {
                return self.subcrack_step(sid, st, &s);
            }
            s @ (Sec::Nod | Sec::NodBuy | Sec::NodAt(..) | Sec::NodNo) => {
                return self.base_nodes_step(sid, st, &s);
            }
            s @ (Sec::Scn(_)
            | Sec::ScnNone
            | Sec::ScnSection(_)
            | Sec::ScnGive(..)
            | Sec::ScnNo(..)
            | Sec::BuyTech(_)
            | Sec::BuyTechOk(_)
            | Sec::BuyTechAt(..)
            | Sec::BuyTechNo) => return self.science_step(sid, st, &s),
            s @ (Sec::Exam
            | Sec::ExamCure(_)
            | Sec::ExamCureAll
            | Sec::ExamNo
            | Sec::ExamExit
            | Sec::Stims
            | Sec::StimBuy(_)
            | Sec::StimNo) => return self.mc_step(sid, st, &s),
            s @ (Sec::TakeNod
            | Sec::TakeNodYes(_)
            | Sec::TakeNodNo
            | Sec::GiveNod
            | Sec::GiveNodYes(_)
            | Sec::GiveNodNo) => return self.nodes_step(sid, st, &s),
            s @ (Sec::TakeDebt
            | Sec::TakeDebtYes(_)
            | Sec::TakeDebtNo
            | Sec::RetDebt
            | Sec::Deposit
            | Sec::DepositYes(_)
            | Sec::DepositSum(_)
            | Sec::DepositNo
            | Sec::RetDeposit
            | Sec::Policy
            | Sec::PolicyAsk
            | Sec::PolicyYes
            | Sec::PolicyNo) => return self.bank_step(sid, st, &s),
            s @ (Sec::Invest | Sec::InvestYes(_) | Sec::InvestFor(_) | Sec::InvestNo) => {
                return self.invest_step(sid, st, &s);
            }
            s @ (Sec::Trade | Sec::TradeGo(_) | Sec::TradeBuy(..) | Sec::TradeNo) => {
                return self.market_step(sid, st, &s);
            }
            repair => return Some(self.repair_step(sid, st, repair)),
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
