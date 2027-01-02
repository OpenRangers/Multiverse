//! Экран правительства `ML.Gov`: портрет и фон зала по расе, текст правительства,
//! ответы строками в `TalkPA`; разговор о задании: «Есть ли задание?» — отказ или
//! предложение доставки, торг «полегче / потруднее» — у клиента, согласие и «мне надо
//! подумать» — команды серверу; сдача — при открытии экрана.
//!
//! Планетарный бой: предложение `GovReply::Robot` — текст `GovTextStart` и
//! ответы «Я берусь» (серый без модуля боя), «отказываюсь», «никогда больше» (вопрос «да» / «нет» — у клиента), «Пока»;
//! после «Я берусь» — реплика поддержки и вид поддержки ([`robot_support`]); итог боя — реплика с `<Money>`, после сдачи
//! — «нормально» / «в тюрьму» ([`on_robot_end`]).
//!
//! Портрет: «покой» крутится; открытие, конец хода и выбранный ответ дают круг «речи»
//! ([`Portrait`]).
//!
//! Взятка: ответ меню, вопрос с ценой, «да» (при деньгах ≥ цены) и «нет», у пиратской
//! — `GotoPB`; варианты текстов и цену шлёт сервер (`GovView::bribe`), оплату — команда `GovBribe` ([`bribe_act`]).
//! Купить карту: то же с `GovView::map` и командой `GovBuyMap` ([`map_act`]); ответы
//! «взятка» и «карта» в главном меню — [`main_extras`].
//!
//! Поручиться за заключённых: список от сервера (`GovView::prisoners`), вопрос со
//! строками заключённых, ответ на каждого (серый при нехватке денег), «нет»; выкуп — команда `GovBail` ([`bail_act`]).
//!
//! Тюрьма игрока: приветствие «тюрьма» или «после тюрьмы» от сервера
//! (`GovView::prison`) — реплика и единственный ответ ([`prison_talk`]); при «войне» кнопки панели планеты, выход и
//! «конец хода» не работают.
//!
//! Главная пиратская планета пиратов — панель `GovPirateClan` и фон `Bm.Gov.PirateBG`. Прокрутка текста — `textscroll`, ответов — как у станции. Звуки зала — общие
//! фоновые звуки экрана (`form_sound`, раздел — раса + 1), музыка (п. 7) — `audio`. Строки ответов — как у станции.
//!
//! Разговор скрипта в правительстве: реплика и ответы сервера
//! (`ServerMsg::Talk` с `kind` `"Planet"`) встают вместо разговора правительства ([`Talk::script`]), ответ —
//! `TalkAnswer`.

use crate::assets::Sheet;
use crate::forms::{Form, Kind, Rect};
use mv_media::aft::Font;
use mv_proto::{
    BribeInfo, GovReply, GovView as Reply, MapInfo, PrisonerInfo, QuestInfo, QuestOffer, RobotEnd,
    RobotOffer,
};

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
/// Подстановки на экране правительства — синим.
const BLUE: &str = "0,50,200";

/// Что показывает экран правительства.
pub struct GovView<'a> {
    /// Раса жителей (`Maloc`, `Peleng`, `People`, `Fei`, `Gaal`).
    pub race: &'a str,
    pub pirate: bool,
    /// Главная пиратская планета: у пиратов — панель `GovPirateClan`.
    pub main_pirate: bool,
}

/// Действие ответа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// «Есть ли для меня специальное задание?»
    Ask,
    /// «Я берусь за это задание».
    Accept,
    /// «Мне надо подумать».
    Think,
    /// «Отказываюсь выполнять это задание» — только у планетного квеста.
    QuestClose,
    /// «Полегче».
    Easy,
    /// «Потруднее».
    Hard,
    /// «Пока».
    Exit,
    /// Ответ разговора скрипта: номер для `TalkAnswer`.
    Script(u32),
    /// Планетарный бой: «Я берусь», отказ от этого боя, отказ от всех (вопрос: «да» / «нет»),
    /// вид поддержки 1…3; после сдачи — «нормально» и «в тюрьму».
    RobotTake,
    RobotClose,
    RobotRejectAll,
    RejectYes,
    RejectNo,
    Support(u8),
    SurrenderNormal,
    SurrenderPrison,
    /// Взятка: ответ меню, «да», «нет».
    Bribe,
    BribeYes,
    BribeNo,
    /// Купить карту: ответ меню, «да», «нет».
    Map,
    MapYes,
    MapNo,
    /// Поручиться за заключённых: ответ меню, выкуп корабля `id`, «нет».
    Bail,
    BailShip(u32),
    BailNo,
    /// Тюрьма: «в тюрьму» и «продолжить» после победы — подпись от сервера.
    GoToPrison,
    PrisonContinue,
}

impl Act {
    fn key(self) -> &'static str {
        match self {
            Act::Ask => "FormGov.I_QueryQuest",
            Act::Accept => "FormGov.I_QuestAccept",
            Act::Think => "FormGov.I_QuestReject",
            Act::QuestClose => "FormGov.I_PlanetQuestClose",
            Act::Easy => "FormGov.I_QuestEasy",
            Act::Hard => "FormGov.I_QuestDifficult",
            Act::Exit => "FormGov.I_Exit",
            Act::Script(_) => "",
            Act::RobotTake => "FormGov.I_QuestAccept",
            Act::RobotClose => "FormGov.I_PlanetBattleQuestClose",
            Act::RobotRejectAll => "FormGov.I_PlanetBattleRejectAll",
            Act::RejectYes => "FormGov.I_PlanetBattleRejectAllConfirmYes",
            Act::RejectNo => "FormGov.I_PlanetBattleRejectAllConfirmNo",
            Act::Support(1) => "FormGov.PlanetBattle.PlayerBeforeBattleNone",
            Act::Support(2) => "FormGov.PlanetBattle.PlayerBeforeBattleHelp",
            Act::Support(_) => "FormGov.PlanetBattle.PlayerBeforeBattleDamage",
            Act::SurrenderNormal => "FormGov.PlanetBattle.PlayerAfterCancelNormal",
            Act::SurrenderPrison => "FormGov.PlanetBattle.PlayerAfterCancelPrison",
            Act::Bribe => BRIBE[0],
            Act::BribeYes => BRIBE[2],
            Act::BribeNo => BRIBE[3],
            Act::Map => "FormGov.BuyMap.I_BuyMap",
            Act::MapYes => "FormGov.BuyMap.PlayerOk",
            Act::MapNo => "FormGov.BuyMap.PlayerNO",
            Act::Bail => "FormGov.GuarantPrison.PlayerAsk",
            Act::BailShip(_) => "FormGov.GuarantPrison.PlayerOk",
            Act::BailNo => "FormGov.GuarantPrison.PlayerNo",
            Act::GoToPrison => "FormGov.Prison.PlayerGoToPrison",
            Act::PrisonContinue => "FormGov.I_Continue",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Act::Ask => "Ask",
            Act::Accept => "Accept",
            Act::Think => "Think",
            Act::QuestClose => "QuestClose",
            Act::Easy => "Easy",
            Act::Hard => "Hard",
            Act::Exit => "Exit",
            Act::Script(_) => "Script",
            Act::RobotTake => "RobotTake",
            Act::RobotClose => "RobotClose",
            Act::RobotRejectAll => "RobotRejectAll",
            Act::RejectYes => "RejectYes",
            Act::RejectNo => "RejectNo",
            Act::Support(1) => "Support1",
            Act::Support(2) => "Support2",
            Act::Support(_) => "Support3",
            Act::SurrenderNormal => "SurrenderNormal",
            Act::SurrenderPrison => "SurrenderPrison",
            Act::Bribe => "Bribe",
            Act::BribeYes => "BribeYes",
            Act::BribeNo => "BribeNo",
            Act::Map => "Map",
            Act::MapYes => "MapYes",
            Act::MapNo => "MapNo",
            Act::Bail => "Bail",
            Act::BailShip(_) => "BailShip",
            Act::BailNo => "BailNo",
            Act::GoToPrison => "GoToPrison",
            Act::PrisonContinue => "PrisonContinue",
        }
    }
}

/// Разговор: текст правительства, ответы, предложение и уровень торга −1…+1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    pub text: String,
    pub menu: Vec<Act>,
    pub offer: Option<QuestOffer>,
    pub haggle: i8,
    /// Разговор скрипта поверх правительства: ответы (номер, текст, серый) — вместо меню.
    pub script: Option<Vec<(u32, String, bool)>>,
    /// Строки вставок третьего блока скриптов: номер для `TalkAnswer`, текст,
    /// серый — над меню.
    pub injects: Vec<(u32, String, bool)>,
    /// Предложение планетарного боя: после «Я берусь» — его реплика поддержки.
    pub robot: Option<RobotOffer>,
    /// Серые ответы меню (без действия): «Я берусь» без модуля боя.
    pub blocked: Vec<Act>,
    /// Почему модуля боя нет — приписка под текстом предложения ([`robot_module`]).
    pub no_module: Option<String>,
    /// Зерно варианта подписи «в тюрьму» после сдачи (`PlayerAfterCancelPrison`, `RobotEnd::answers[0]`).
    pub prison_pick: u32,
    /// Готовые подписи ответов (вместо ключа действия): варианты и подстановки взятки.
    pub labels: Vec<(Act, String)>,
    /// Правила скриптов строкам `menu`: подстрока, режим — 1 серая, от 2 скрыта.
    pub rules: Vec<(String, i32)>,
}

/// Ключи текстов взятки по порядку [`BribeInfo::picks`].
const BRIBE: [&str; 7] = [
    "FormGov.Bribe.I_Bribe",
    "FormGov.Bribe.Question",
    "FormGov.Bribe.Ok",
    "FormGov.Bribe.No",
    "FormGov.Bribe.QuestionOk",
    "FormGov.Bribe.QuestionNo",
    "FormGov.Bribe.GotoPB",
];

/// Ответы «взятка», «купить карту» и «залог» в главном меню: после «Есть ли задание?», если они есть
/// (`b`, `m`, `jail`), иначе убраны. Главное меню — ответы «задание» и «Пока» (с ними — прежние встроенные); при
/// `no_quest` (созвездие 20, протокол 74) ответа «задание» нет.
pub fn main_extras(
    talk: &mut Talk,
    b: Option<&BribeInfo>,
    m: Option<&MapInfo>,
    jail: &[PrisonerInfo],
    no_quest: bool,
    c: &Ctx,
) {
    talk.menu
        .retain(|a| !matches!(a, Act::Bribe | Act::Map | Act::Bail));
    talk.labels.retain(|(a, _)| *a != Act::Bribe);
    // Главное меню — «задание» и «Пока»; без ответа «задание» — «Пока».
    let main = talk.menu == [Act::Ask, Act::Exit] || (no_quest && talk.menu == [Act::Exit]);
    if talk.script.is_some() || !main {
        return;
    }
    if no_quest {
        talk.menu.retain(|a| *a != Act::Ask);
    }
    let mut at = usize::from(!no_quest);
    if let Some(b) = b {
        talk.menu.insert(at, Act::Bribe);
        talk.labels
            .push((Act::Bribe, variant(c, BRIBE[0], b.picks[0])));
        at += 1;
    }
    if m.is_some() {
        talk.menu.insert(at, Act::Map);
        at += 1;
    }
    if !jail.is_empty() {
        talk.menu.insert(at, Act::Bail);
    }
}

/// Поручиться за заключённых: «поручиться» — текст `PlanetAsk` и строки ` - ShipRow` по
/// заключённым (`<Ship>`, `<Cost>` синим), ответ `PlayerOk` на каждого (серый при деньгах `money` < цены) и «нет»;
/// выкуп — `PlanetAfterOk` (команду шлёт экран), «нет» — `PlanetAfterNo`; затем главное меню.
pub fn bail_act(talk: &Talk, act: Act, jail: &[PrisonerInfo], c: &Ctx, money: u64) -> Talk {
    let marks = |s: String, p: &PrisonerInfo| {
        s.replace("<Ship>", &blue(&p.name))
            .replace("<Cost>", &blue(&p.price.to_string()))
    };
    match act {
        Act::Bail => {
            let mut text = text_of(c, "FormGov.GuarantPrison.PlanetAsk").unwrap_or_default();
            let row = text_of(c, "FormGov.GuarantPrison.ShipRow").unwrap_or_default();
            let ok = text_of(c, "FormGov.GuarantPrison.PlayerOk").unwrap_or_default();
            let mut t = Talk::default();
            for p in jail {
                text.push_str(&format!("\n - {}", marks(row.clone(), p)));
                let a = Act::BailShip(p.ship);
                t.menu.push(a);
                t.labels.push((a, marks(ok.clone(), p)));
                if i64::try_from(money).unwrap_or(i64::MAX) < p.price {
                    t.blocked.push(a);
                }
            }
            t.menu.push(Act::BailNo);
            t.text = text;
            t
        }
        Act::BailShip(_) => {
            Talk::main(text_of(c, "FormGov.GuarantPrison.PlanetAfterOk").unwrap_or_default())
        }
        Act::BailNo => {
            Talk::main(text_of(c, "FormGov.GuarantPrison.PlanetAfterNo").unwrap_or_default())
        }
        _ => talk.clone(),
    }
}

/// Купить карту: «карта» — вопрос `GovAsk` (`<Name>` — имя созвездия, `<Money>` — цена, синим) с
/// «да» (только при деньгах `money` ≥ цены) и «нет»; «да» — `GovAfterOk` (покупку шлёт экран), «нет» — `GovAfterNo`;
/// затем главное меню.
pub fn map_act(talk: &Talk, act: Act, m: Option<&MapInfo>, c: &Ctx, money: u64) -> Talk {
    let Some(m) = m else {
        return talk.clone();
    };
    match act {
        Act::Map => {
            let name =
                (c.lang)(&format!("Constellations.Name.{}", m.place + 1)).unwrap_or_default();
            let text = variant(c, "FormGov.BuyMap.GovAsk", m.picks[0])
                .replace("<Name>", &blue(&name))
                .replace("<Money>", &blue(&m.price.to_string()));
            let mut menu = Vec::new();
            if i64::try_from(money).unwrap_or(i64::MAX) >= m.price {
                menu.push(Act::MapYes);
            }
            menu.push(Act::MapNo);
            Talk {
                text,
                menu,
                ..Talk::default()
            }
        }
        Act::MapYes => Talk::main(variant(c, "FormGov.BuyMap.GovAfterOk", m.picks[1])),
        Act::MapNo => Talk::main(variant(c, "FormGov.BuyMap.GovAfterNo", m.picks[2])),
        _ => talk.clone(),
    }
}

/// Взятка: «взятка» — у пиратской `GotoPB` и главное меню, иначе вопрос с ценой и ответами
/// «да» (только при деньгах `money` ≥ цены) и «нет»; «да» — `QuestionOk` (оплату шлёт экран), «нет» — `QuestionNo`;
/// затем главное меню. `<Money>` — цена, `<Planet>` — имя планеты, синим.
pub fn bribe_act(
    talk: &Talk,
    act: Act,
    b: Option<&BribeInfo>,
    c: &Ctx,
    money: u64,
    planet: &str,
) -> Talk {
    let Some(b) = b else {
        return talk.clone();
    };
    let price = b.price.unwrap_or(0);
    let marks = |s: String| {
        s.replace("<Money>", &blue(&price.to_string()))
            .replace("<Planet>", &blue(planet))
    };
    match (act, b.price) {
        (Act::Bribe, None) => Talk::main(variant(c, BRIBE[6], b.picks[6])),
        (Act::Bribe, Some(p)) => {
            let mut menu = Vec::new();
            if i64::try_from(money).unwrap_or(i64::MAX) >= p {
                menu.push(Act::BribeYes);
            }
            menu.push(Act::BribeNo);
            Talk {
                text: marks(variant(c, BRIBE[1], b.picks[1])),
                menu,
                labels: vec![
                    (Act::BribeYes, marks(variant(c, BRIBE[2], b.picks[2]))),
                    (Act::BribeNo, variant(c, BRIBE[3], b.picks[3])),
                ],
                ..Talk::default()
            }
        }
        (Act::BribeYes, _) => Talk::main(marks(variant(c, BRIBE[4], b.picks[4]))),
        (Act::BribeNo, _) => Talk::main(variant(c, BRIBE[5], b.picks[5])),
        _ => talk.clone(),
    }
}

impl Talk {
    /// Клиент сам вернулся в главное меню (взятка, карта, залог, отказ от вопроса о боях; до [`main_extras`]): меню
    /// собирает сервер — просьба [`mv_proto::Cmd::GovMenu`].
    pub fn is_main(&self) -> bool {
        self.menu == [Act::Ask, Act::Exit]
    }

    /// Открыт вопрос, который ведёт клиент: строкам вставок под ним не место, они придут с возвратом в меню.
    pub fn asks(&self) -> bool {
        let no = |a: &Act| matches!(a, Act::BribeNo | Act::MapNo | Act::BailNo | Act::RejectNo);
        self.menu.iter().any(no)
    }

    /// Главное меню с текстом.
    pub fn main(text: String) -> Self {
        Talk {
            text,
            menu: vec![Act::Ask, Act::Exit],
            ..Talk::default()
        }
    }
}

/// Что нужно для подстановок текста задания.
pub struct Ctx<'a> {
    /// Имя игрока (`<Player>`).
    pub player: &'a str,
    /// Звание коалиции игрока 0…7.
    pub rank: u8,
    /// Текущие сутки `N`.
    pub day: i32,
    pub star: &'a dyn Fn(u32) -> String,
    /// Дата суток, как в нижней панели.
    pub date: &'a dyn Fn(i32) -> String,
    pub lang: &'a dyn Fn(&str) -> Option<String>,
}

fn blue(s: &str) -> String {
    format!("<color={BLUE}>{s}</color>")
}

pub(super) fn text_of(c: &Ctx, key: &str) -> Option<String> {
    let v: Vec<String> = (0..)
        .map_while(|i| (c.lang)(&format!("{key}:{i}")))
        .collect();
    let s = if v.is_empty() {
        (c.lang)(key)?
    } else {
        v.join("\n")
    };
    Some(marked(c, &s))
}

/// Разметка текста игры: цвета, переводы строк, имя игрока.
fn marked(c: &Ctx, s: &str) -> String {
    mv_core::dialog::dialog_colors(s, &format!("<color={BLUE}>"))
        .replace("<br>", "\n")
        .replace("<ll>", "\n \n")
        // В репликах модов бывает пробел перед концом метки.
        .replace("<Player >", "<Player>")
        .replace("<Player>", &blue(c.player))
}

/// Вариант текста (протокол 14, `GovLine`): ключи `<ключ>`, `<ключ>1`, `<ключ>2`, … — берётся `pick mod число`.
fn variant(c: &Ctx, key: &str, pick: u32) -> String {
    let all: Vec<String> = (0..)
        .map_while(|i| {
            let k = if i == 0 {
                key.to_string()
            } else {
                format!("{key}{i}")
            };
            text_of(c, &k)
        })
        .collect();
    if all.is_empty() {
        return String::new();
    }
    all[pick as usize % all.len()].clone()
}

/// Блок текстов задания по виду: 0 — доставка, 1 — уничтожить корабль, 3 — защитить
/// систему, 4 — защитить корабль.
pub fn quest_block(kind: u8) -> &'static str {
    match kind {
        1 => "KillShip",
        3 => "DefSystem",
        4 => "DefShip",
        _ => "SendLetter",
    }
}

/// Метки задания — синим: у кораблей-целей ещё `<Ship>`, `<FullShip>` и `<InStar>` — звезда,
/// где цель сейчас.
fn quest_marks(c: &Ctx, s: String, q: &QuestInfo, parsec: Option<i64>) -> String {
    let mut s = s
        .replace("<Ship>", &blue(&q.target_name))
        .replace("<FullShip>", &blue(&q.target_full))
        .replace("<InStar>", &blue(&(c.star)(q.target_star)))
        .replace("<ToPlanet>", &blue(&q.target_name))
        .replace("<ToStar>", &blue(&(c.star)(q.target_star)))
        .replace("<FromPlanet>", &blue(&q.planet_name))
        .replace("<FromStar>", &blue(&(c.star)(q.planet_star)))
        .replace("<Date>", &blue(&(c.date)(q.deadline)))
        .replace("<Day>", &blue(&(q.deadline - c.day).to_string()))
        .replace("<Money>", &blue(&q.reward.to_string()));
    if let Some(p) = parsec {
        s = s.replace("<Parsec>", &blue(&p.to_string()));
    }
    s
}

/// Предложение после торга `haggle`: «полегче» — срок +шаг, награда −шаг; «потруднее» — наоборот. У охраны
/// (виды 3, 4) срок — в обратную сторону: «потруднее» — охранять дольше.
pub fn haggled(o: &QuestOffer, haggle: i8) -> QuestInfo {
    let h = i32::from(haggle);
    let mut q = o.quest.clone();
    let sign = if matches!(q.kind, 3 | 4) { -1 } else { 1 };
    q.deadline -= sign * h * o.step_days;
    q.reward += h * o.step_reward;
    q
}

/// Описание предложения: `Quest.SendLetter.<номер>.Start` с метками.
pub(super) fn offer_text(c: &Ctx, o: &QuestOffer, haggle: i8) -> String {
    let q = haggled(o, haggle);
    let mut text = quest_text(c, &q);
    // Охрана корабля, пока технологии галактики ниже 7: строка о поиске в инфоцентре.
    if o.extra
        && let Some(s) = text_of(c, "Quest.DefShip.AddText")
    {
        text = format!("{text}\n{s}");
    }
    quest_marks(c, text, &q, Some(o.parsec))
}

/// Текст из файла планетного квеста (`<Ranger>` — игрок), прочие подстановки — [`quest_marks`].
fn planet_quest_text(c: &Ctx, s: &str) -> String {
    marked(c, &s.replace("\r\n", "\n")).replace("<Ranger>", &blue(c.player))
}

/// Описание задания до подстановок: у планетного квеста — из его файла, у прочих
/// — по виду и номеру.
fn quest_text(c: &Ctx, q: &QuestInfo) -> String {
    if q.kind == PLANET_QUEST {
        return planet_quest_text(c, &q.text);
    }
    let block = quest_block(q.kind);
    text_of(c, &format!("Quest.{block}.{}.Start", q.number)).unwrap_or_default()
}

/// Ответы на предложении: «Полегче» нет на −1, «Потруднее» — на +1; у планетного квеста (вид 2) —
/// «Отказываюсь выполнять это задание».
fn offer_menu(haggle: i8, planet_quest: bool) -> Vec<Act> {
    let mut m = vec![Act::Accept, Act::Think];
    if haggle > -1 {
        m.push(Act::Easy);
    }
    if haggle < 1 {
        m.push(Act::Hard);
    }
    if planet_quest {
        m.push(Act::QuestClose);
    }
    m.push(Act::Exit);
    m
}

/// Вид планетного квеста.
const PLANET_QUEST: u8 = 2;

/// Журнал заданий: по каждому заданию игрока — «Задание в процессе выполнения», дни до срока, заказчик, пустая
/// строка и описание. На нижней панели это сообщение вида 3; цвет подстановок меняет вызывающий код.
pub fn journal(quests: &[QuestInfo], c: &Ctx) -> String {
    quests
        .iter()
        .map(|q| {
            // Выполнено и ждёт сдачи — `Accepted`.
            let state = if q.done {
                text_of(c, "Quest.Info.CurQuests.Accepted")
            } else {
                text_of(c, "Quest.Info.CurQuests.NotAccepted")
            }
            .unwrap_or_default();
            let days = text_of(c, "Quest.Info.CountDay")
                .unwrap_or_default()
                .replace("<Day>", &blue(&(q.deadline - c.day).to_string()));
            let from = text_of(c, "Quest.Info.FromPlanet")
                .unwrap_or_default()
                .replace("<Planet>", &blue(&q.planet_name))
                .replace("<System>", &blue(&(c.star)(q.planet_star)));
            format!(
                "{state}\n{days}\n{from}\n \n{}",
                quest_marks(c, quest_text(c, q), q, None)
            )
        })
        .collect::<Vec<_>>()
        .join("\n \n")
}

/// Приветствие: текст правила `GovGreetings.<n>.Text`; подстановки сервера — планета-цель, её
/// звезда и числа товара правила здесь и там, клиента — `<Player>`, `<CurPlanet>`, `<CurStar>` (`here`). Значения —
/// синим, как жёлтое в тексте. `<PlayerRank>` — название звания коалиции `Rank.<имя>.Name`.
/// Названия званий коалиции 0…7 в ключах `Rank.<имя>.Name`.
const RANKS: [&str; 8] = [
    "Rookie",
    "Cadet",
    "Pilot",
    "Wingman",
    "Leader",
    "Ace",
    "Commander",
    "Admiral",
];

/// Название звания игрока для `<PlayerRank>`.
fn rank_name(c: &Ctx) -> String {
    let k = RANKS[usize::from(c.rank).min(7)];
    (c.lang)(&format!("Rank.{k}.Name")).unwrap_or_default()
}

pub fn greeting(g: &mv_proto::GreetingInfo, c: &Ctx, here: (&str, &str)) -> String {
    let Some(mut s) = text_of(c, &format!("GovGreetings.{}.Text", g.rule)) else {
        return String::new();
    };
    s = s
        .replace("<PlayerRank>", &blue(&rank_name(c)))
        .replace("<CurPlanet>", &blue(here.0))
        .replace("<CurStar>", &blue(here.1))
        .replace("<ToPlanet>", &blue(&g.to_planet))
        .replace("<ToStar>", &blue(&g.to_star));
    for (place, goods) in [("CurPlanet", &g.goods), ("ToPlanet", &g.to_goods)] {
        if let Some(v) = goods {
            for (k, n) in [("Cnt", v.cnt), ("Sale", v.sale), ("Buy", v.buy)] {
                s = s.replace(&format!("<{place}Goods{k}>"), &blue(&n.to_string()));
            }
        }
    }
    s
}

/// Ответ сервера (протокол 14) → новый разговор: приветствие при входе (протокол 16), сдача заменяет текст,
/// затем ответ на команду. `here` — имена текущей планеты и звезды.
pub fn on_reply(talk: &Talk, r: &Reply, c: &Ctx, here: (&str, &str)) -> Talk {
    // Тюрьма (протокол 76): при ней других ответов, сдачи и церемонии нет.
    if let Some(p) = &r.prison {
        return prison_talk(p, c, here);
    }
    // Церемония освобождения: готовый текст сервера и один ответ — выход на экран
    // планеты; приветствия и сдачи в этот вход нет.
    if let Some(cer) = r.ceremony.as_deref().filter(|s| !s.trim().is_empty()) {
        let bye = text_of(c, "FormGov.PlayerAfterCongratulationsLiberator").unwrap_or_default();
        return Talk {
            text: cer.trim_end().to_string(),
            menu: vec![Act::Exit],
            labels: vec![(Act::Exit, bye)],
            ..Talk::default()
        };
    }
    let mut t = talk.clone();
    if r.reply.is_none()
        && let Some(g) = &r.greeting
    {
        t = Talk::main(greeting(g, c, here));
    }
    if let Some(done) = &r.handed {
        // Планетный квест: поздравление — из его файла, в `Lang.dat` его нет.
        let s = if done.text.is_empty() {
            text_of(c, &done.key).unwrap_or_default()
        } else {
            planet_quest_text(c, &done.text)
        };
        let text = quest_marks(c, s, &done.quest, None) + &award_tail(c, &done.award, done.points);
        t = Talk::main(text);
    }
    match &r.reply {
        None => {}
        // Готовое задание сдано на возврате в меню — его текст вместо текста отказа.
        Some(GovReply::Refuse(_)) if r.handed.is_some() => t.injects = talk.injects.clone(),
        // Отказ — снова главное меню: строки вставок прежние, пока сервер не пришлёт новые.
        Some(GovReply::Refuse(line)) => {
            // Отказ на согласие: пока игрок читал предложение, задание взял напарник.
            let late = talk.offer.is_some() && line.key.ends_with(".YouHaveQuest");
            let text = if late {
                "Вы опоздали: это задание только что взял ваш напарник.".to_string()
            } else {
                variant(c, &line.key, line.pick)
            };
            t = Talk {
                injects: talk.injects.clone(),
                ..Talk::main(text)
            }
        }
        Some(GovReply::Offer(o)) => {
            t = Talk {
                text: offer_text(c, o, 0),
                menu: offer_menu(0, o.quest.kind == PLANET_QUEST),
                offer: Some(o.clone()),
                haggle: 0,
                ..Talk::default()
            }
        }
        Some(GovReply::Taken { line, .. }) => {
            t = Talk {
                text: variant(c, &line.key, line.pick),
                menu: vec![Act::Exit],
                ..Talk::default()
            }
        }
        Some(GovReply::Declined) => {
            t = Talk {
                text: text_of(c, "FormGov.PlayerDontTakeQuest").unwrap_or_default(),
                menu: vec![Act::Exit],
                ..Talk::default()
            }
        }
        // Планетарный бой: текст карты, «Я берусь» серый без модуля боя.
        Some(GovReply::Robot(o)) => {
            let text = robot_start(
                c,
                &format!("RobotsMap.{}.GovTextStart", o.map_id),
                here,
                o.win_range,
            );
            let offer = Talk {
                text,
                menu: vec![
                    Act::RobotTake,
                    Act::RobotClose,
                    Act::RobotRejectAll,
                    Act::Exit,
                ],
                robot: Some(o.clone()),
                ..Talk::default()
            };
            t = robot_module(&offer, super::robot_battle::unavailable());
        }
    }
    t
}

/// Приветствие тюрьмы: реплика-вариант (`GovBeforePrison…` / `GovAfterPrison…`) с
/// подстановкой игрока (синим), единственный ответ — вариант по ключу и зерну сервера: «в тюрьму» или «продолжить»
/// (`freed`).
pub fn prison_talk(p: &mv_proto::PrisonView, c: &Ctx, here: (&str, &str)) -> Talk {
    let act = if p.freed {
        Act::PrisonContinue
    } else {
        Act::GoToPrison
    };
    let text = robot_marks(&variant(c, &p.text.key, p.text.pick), here)
        .replace("<Player>", &blue(c.player));
    // Ответ — тоже вариант.
    let label = Some(variant(c, &p.answer.key, p.answer.pick))
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| text_of(c, act.key()).unwrap_or_default());
    Talk {
        text,
        menu: vec![act],
        labels: vec![(act, label)],
        ..Talk::default()
    }
}

/// Хвост текста сдачи и победы в бою: строки дополнительной награды от сервера (подстановки жёлтым —
/// экран перекрасит в синий), затем пустая строка и опыт `PlanetCongratulations.Quest.AddPoints` целиком зелёным
/// `45,105,45`. Опыта нет — строки опыта нет.
fn award_tail(c: &Ctx, award: &str, points: i64) -> String {
    let mut s = String::new();
    let award = award.trim_end();
    if !award.is_empty() {
        s.push('\n');
        s.push_str(award);
    }
    if points > 0
        && let Some(p) = text_of(c, "PlanetCongratulations.Quest.AddPoints")
    {
        let p = p.replace("<Points>", &points.to_string());
        s.push_str(&format!("\n \n<color=45,105,45>{p}</color>"));
    }
    s
}

/// До выбора подкрепления известны только границы награды за победу.
/// В конце боя правительство называет уже начисленную сумму.
pub(super) fn robot_start(
    c: &Ctx,
    key: &str,
    here: (&str, &str),
    range: Option<[i64; 2]>,
) -> String {
    let mut text = robot_marks(&text_of(c, key).unwrap_or_default(), here);
    if text.contains("<Money>") {
        let sum = match range {
            Some([lo, hi]) if lo != hi => format!("{lo}–{hi}"),
            Some([n, _]) => n.to_string(),
            None => "?".into(),
        };
        text = text.replace("<Money>", &blue(&sum));
    }
    text
}

/// Подстановки места в текстах боя: `<Planet>`, `<Star>` — синим (`here` — планета и звезда).
pub(super) fn robot_marks(s: &str, here: (&str, &str)) -> String {
    s.replace("<Planet>", &blue(here.0))
        // В благодарности за бой планету задания также обозначают ToPlanet.
        .replace("<ToPlanet>", &blue(here.0))
        .replace("<Star>", &blue(here.1))
}

/// Предложение боя с модулем боя (`why` — `None`) или без него: причина под текстом, «Я берусь» серый.
pub fn robot_module(talk: &Talk, why: Option<String>) -> Talk {
    let mut t = talk.clone();
    let tail = |w: &String| format!("\n \n{w}");
    if let Some(old) = t.no_module.take()
        && let Some(s) = talk.text.strip_suffix(&tail(&old))
    {
        t.text = s.to_string();
    }
    t.blocked.retain(|a| *a != Act::RobotTake);
    if let Some(w) = &why {
        t.text.push_str(&tail(w));
        t.blocked.push(Act::RobotTake);
    }
    t.no_module = why;
    t
}

/// После «Я берусь»: реплика `before` и виды поддержки; у карты без подкреплений
/// ответа «подкрепление» нет.
pub fn robot_support(talk: &Talk, c: &Ctx) -> Talk {
    let Some(o) = &talk.robot else {
        return talk.clone();
    };
    let mut menu = vec![Act::Support(1)];
    if !o.no_reinforcements {
        menu.push(Act::Support(2));
    }
    menu.push(Act::Support(3));
    Talk {
        text: variant(c, &o.before.key, o.before.pick),
        menu,
        robot: Some(o.clone()),
        ..Talk::default()
    }
}

/// «Никогда больше»: вопрос `…RejectAllConfirm` с ответами «да» (команда серверу) и «нет» — текст
/// `…ConfirmAfterNo` и главное меню.
pub fn robot_reject(talk: &Talk, act: Act, c: &Ctx) -> Talk {
    match act {
        Act::RobotRejectAll => Talk {
            text: text_of(c, "FormGov.I_PlanetBattleRejectAllConfirm").unwrap_or_default(),
            menu: vec![Act::RejectYes, Act::RejectNo],
            robot: talk.robot.clone(),
            ..Talk::default()
        },
        Act::RejectNo => Talk::main(
            text_of(c, "FormGov.I_PlanetBattleRejectAllConfirmAfterNo").unwrap_or_default(),
        ),
        _ => talk.clone(),
    }
}

/// Итог планетарного боя владельцу: реплика правительства (`<Money>` — деньги боя); после сдачи — ответы
/// «нормально» и «в тюрьму». Реплики нет (Террон, скрипт) — `None`.
pub fn on_robot_end(e: &RobotEnd, c: &Ctx, here: (&str, &str)) -> Option<Talk> {
    let line = e.line.as_ref()?;
    let mut text = robot_marks(&variant(c, &line.key, line.pick), here)
        .replace("<Money>", &blue(&e.money.to_string()));
    // Победа (итог 3): дополнительная награда и опыт.
    if !e.surrender {
        text += &award_tail(c, &e.award, e.exp);
    }
    Some(if e.surrender {
        Talk {
            text,
            menu: vec![Act::SurrenderNormal, Act::SurrenderPrison],
            prison_pick: e.answers[0],
            ..Talk::default()
        }
    } else {
        Talk::main(text)
    })
}

/// Подпись-вариант: ключи `<ключ>`, `<ключ>1`, … — `pick mod число`.
fn label_variant(lang: &dyn Fn(&str) -> Option<String>, key: &str, pick: u32) -> Option<String> {
    let all: Vec<String> = (0..)
        .map_while(|i| {
            if i == 0 {
                lang(key)
            } else {
                lang(&format!("{key}{i}"))
            }
        })
        .collect();
    (!all.is_empty()).then(|| all[pick as usize % all.len()].clone())
}

/// Торг на экране: `FormGov.CheckQuest.Easy` / `.Difficult` и новое описание.
pub fn haggle(talk: &Talk, act: Act, c: &Ctx) -> Talk {
    let Some(o) = &talk.offer else {
        return talk.clone();
    };
    let (h, key) = match act {
        Act::Easy => ((talk.haggle - 1).max(-1), "FormGov.CheckQuest.Easy"),
        Act::Hard => ((talk.haggle + 1).min(1), "FormGov.CheckQuest.Difficult"),
        _ => return talk.clone(),
    };
    let head = text_of(c, key).unwrap_or_default();
    Talk {
        text: format!("{head}\n{}", offer_text(c, o, h)),
        menu: offer_menu(h, o.quest.kind == PLANET_QUEST),
        offer: Some(o.clone()),
        haggle: h,
        ..Talk::default()
    }
}

/// Длительность круга анимации: сумма задержек `.gai`, без них — по 50 мс на кадр (как у рисования формы).
fn period_ms(s: &Sheet) -> u64 {
    if s.seq.is_empty() {
        u64::from(s.n.max(1)) * 50
    } else {
        s.seq.iter().map(|f| u64::from(f.1.max(1))).sum()
    }
}

/// Портрет правительства: круги «покоя» `Gov_Anim0` и «речи» `Gov_Anim1` друг за другом, каждый — с
/// кадра 0. Открытие экрана и свой «конец хода» — сразу круг «речи» ([`Portrait::speak`]); выбранный ответ и возврат с
/// экрана корабля — отметка [`Portrait::queued`]: она ждёт конца текущего круга. При `AnimGov` 0 и 1 «речи» нет, при 0 —
/// только первый кадр.
#[derive(Default, Debug, Clone)]
pub struct Portrait {
    start: Option<u64>,
    speaking: bool,
    pub queued: bool,
}

impl Portrait {
    /// «Речь» с кадра 0 сразу, с момента `now` (часы экрана).
    pub fn speak(now: u64) -> Self {
        Self {
            start: Some(now),
            speaking: true,
            queued: false,
        }
    }

    /// Экран с портретом открыт (круги уже идут).
    pub fn is_open(&self) -> bool {
        self.start.is_some()
    }

    /// Возврат с экрана корабля: под ним портрет стоял (`away` мс) — текущий круг доигрывает с того же места, следующий
    /// — «речь» с кадра 0.
    pub fn resume(&mut self, away: u64) {
        self.start = self.start.map(|t| t + away);
        self.queued = true;
    }

    /// Что показать в `now`: «речь» ли и сколько мс от начала круга; `periods` — длина кругов «покоя» и «речи».
    fn step(&mut self, now: u64, mode: i32, periods: [u64; 2]) -> (bool, u64) {
        if mode != 2 {
            (self.speaking, self.queued) = (false, false);
        }
        let mut start = *self.start.get_or_insert(now);
        loop {
            let p = periods[usize::from(self.speaking)].max(1);
            let gone = now.saturating_sub(start);
            if gone < p || (!self.speaking && !self.queued) {
                let t = gone % p;
                self.start = Some(now.saturating_sub(t).max(start));
                return (self.speaking, t);
            }
            start += p;
            self.speaking = std::mem::take(&mut self.queued);
        }
    }

    /// Поставить картинку и кадр в панели включённой расы. `sheet` — лист кадров по ключу картинки; не загружен —
    /// виден «покой», часы кругов идут.
    pub fn draw(&mut self, f: &mut Form, sheet: &mut dyn FnMut(&str) -> Option<Sheet>, now: u64) {
        let group = (RACES.iter().copied())
            .chain(["PirateClan"])
            .filter_map(|r| f.find(&format!("Gov{r}")))
            .find(|&id| f.nodes[id].active);
        // HD-портрет — те же правила на своих узлах.
        let names = if hd_portrait(f.size) {
            ["GovHD_Anim0", "GovHD_Anim1"]
        } else {
            ["Gov_Anim0", "Gov_Anim1"]
        };
        let Some(g) = group else {
            return;
        };
        let (Some(a0), Some(a1)) = (f.find_under(g, names[0]), f.find_under(g, names[1])) else {
            return;
        };
        let mode = super::settings::live().anim_gov;
        // Ход — по задержкам самого `.gai`.
        let mut of = |id: usize| {
            let key = f.nodes[id]
                .param("Image")
                .map(crate::forms::layout::key_of)?;
            sheet(key)
        };
        let (s0, s1) = (of(a0), of(a1));
        let (speaking, frame) = match (&s0, &s1) {
            _ if mode == 0 => (false, Some(0)),
            (Some(s0), Some(s1)) => {
                let (speaking, t) = self.step(now, mode, [period_ms(s0), period_ms(s1)]);
                (speaking, if speaking { s1 } else { s0 }.frame_once(t))
            }
            _ => (false, None),
        };
        // «Речь» в данных выключена, а раскладка считает прямоугольники только включённых элементов: переключили —
        // разложить заново, иначе включённый узел рисуется в пустом прямоугольнике (невидим).
        let flip = f.nodes[a1].active != speaking || f.nodes[a0].active == speaking;
        f.nodes[a0].active = !speaking;
        f.nodes[a1].active = speaking;
        if flip {
            f.relayout();
        }
        let n = &mut f.nodes[if speaking { a1 } else { a0 }];
        match frame {
            Some(k) => n.p.insert("MvFrame".into(), k.to_string()),
            None => n.p.remove("MvFrame"),
        };
    }
}

/// HD-портрет правительства: экран от 1280×960 и настройка «столы» выключена.
pub fn hd_portrait(size: (i32, i32)) -> bool {
    crate::forms::hd::gov_hd(size) && !super::settings::live().tables_gov
}

/// Классический портрет со столом при HD-экране и настройке «столы»: `Y = H div 10`,
/// `TY = Y + (h₀ div 10) · 6`, низ `TY + (hстола div 10) · 9`; если экран ниже низа — оба вниз на разницу. Стол — в
/// `(W div 2 + (W div 2 − wстола) div 2, TY)`; портрет `Gov_Anim<I>` — в
/// `((W div 4) · 3 − w₀ div 2 − I · (x₀ − x₁), Y + I · (h₀ − h₁))`. Стол — `Table`, у пиратской планеты при двух
/// столах — `Table2`. Места — экранные; узлы стоят в панели расы.
pub fn tables(f: &mut Form, race: &str, pirate: bool) {
    let (w, h) = f.size;
    let Some(p) = f.find(&format!("Gov{race}")) else {
        return;
    };
    let (Some(a0), Some(a1)) = (f.find_under(p, "Gov_Anim0"), f.find_under(p, "Gov_Anim1")) else {
        return;
    };
    let t2 = f.find_under(p, "Table2");
    let Some(t) = (if pirate && t2.is_some() {
        t2
    } else {
        f.find_under(p, "Table")
    }) else {
        return;
    };
    let base = f.nodes[p].abs;
    let ((x0, _), (w0, h0)) = (f.nodes[a0].pos, f.nodes[a0].size);
    let ((x1, _), (_, h1)) = (f.nodes[a1].pos, f.nodes[a1].size);
    let (tw, th) = f.nodes[t].size;
    let mut y = h / 10;
    let mut ty = y + (h0 / 10) * 6;
    let low = ty + (th / 10) * 9;
    if h > low {
        y += h - low;
        ty += h - low;
    }
    let at = |x: i32, y: i32| (x - base.0, y - base.1);
    f.nodes[t].pos = at(w / 2 + (w / 2 - tw) / 2, ty);
    f.nodes[t].active = true;
    let x = (w / 4) * 3 - w0 / 2;
    f.nodes[a0].pos = at(x, y);
    f.nodes[a1].pos = at(x - (x0 - x1), y + (h0 - h1));
    f.relayout();
}

/// Заполнить экран: портрет и фон, текст и ответы разговора.
pub fn fill(
    f: &mut Form,
    v: &GovView,
    talk: &Talk,
    lang: &dyn Fn(&str) -> Option<String>,
    font: Option<&Font>,
) {
    let race = if RACES.contains(&v.race) {
        v.race
    } else {
        "People"
    };
    // Главная пиратская планета пиратов — своя панель и фон; иначе раса жителей, даже у пиратской.
    let main = v.main_pirate && v.pirate;
    let race = if main { "PirateClan" } else { race };
    for r in RACES.iter().copied().chain(["PirateClan"]) {
        f.set_active(&format!("Gov{r}"), r == race);
    }
    if let Some(bg) = f
        .find(&format!("Gov{race}"))
        .and_then(|p| f.find_under(p, "BG"))
    {
        let key = if main {
            "Bm.Gov.PirateBG".to_string()
        } else if v.pirate {
            format!("Bm.Gov.{race}PirateBG")
        } else {
            format!("Bm.Gov.2{race}BGi")
        };
        f.nodes[bg].p.insert("Image".into(), format!("GI,{key}"));
    }
    // Портрет «покой» в данных выключен — включает код; «речь» — по кругу после нового текста
    // ([`Portrait`]). При экране от 1280×960 — HD-портрет `GovHD_Anim0/1`, а с настройкой «столы» — классический
    // портрет со столом ([`tables`]).
    let tables_on = crate::forms::hd::gov_hd(f.size) && super::settings::live().tables_gov;
    let hd = hd_portrait(f.size);
    for n in f.nodes.iter_mut() {
        if matches!(
            n.name.as_str(),
            "GovHD_Anim1" | "Table" | "Table2" | "Gov_Anim1"
        ) {
            n.active = false;
        }
        if n.name == "Gov_Anim0" {
            n.active = !hd;
        }
        if n.name == "GovHD_Anim0" {
            n.active = hd;
        }
    }
    if tables_on {
        tables(f, race, v.pirate);
    }
    f.set_text("TalkText", &super::station::dialog_text(&talk.text));
    // Шрифт текста и ответов — по настройке `FontDialog`.
    if let Some(id) = f.find("TalkText") {
        f.nodes[id]
            .p
            .insert("Font".into(), super::settings::dialog_font().into());
    }
    let menu: Vec<(Option<String>, Act, bool)> = match &talk.script {
        Some(s) => s
            .iter()
            .map(|(id, t, b)| (Some(t.clone()), Act::Script(*id), *b))
            .collect(),
        None => talk
            .injects
            .iter()
            .map(|(id, t, b)| (Some(t.clone()), Act::Script(*id), *b))
            .chain(talk.menu.iter().filter_map(|&a| {
                let label = match a {
                    Act::SurrenderPrison => label_variant(lang, a.key(), talk.prison_pick),
                    _ => talk
                        .labels
                        .iter()
                        .find(|(x, _)| *x == a)
                        .map(|(_, s)| s.clone())
                        .or_else(|| lang(a.key())),
                };
                let mode = label.as_ref().map_or(0, |l| {
                    let fits = talk.rules.iter().filter(|r| l.contains(r.0.as_str()));
                    fits.map(|r| r.1).max().unwrap_or(0)
                });
                (mode < 2).then(|| (label, a, mode == 1 || talk.blocked.contains(&a)))
            }))
            .collect(),
    };
    answers(f, &menu, font);
}

/// Ответы строками в `TalkPA`: как у станции — значок встроенным объектом, перенос, высота строки по
/// закрашенным пикселям ([`super::station::row_geometry`]); без шрифта — по 24. Серый ответ скрипта — без действия.
fn answers(f: &mut Form, list: &[(Option<String>, Act, bool)], font: Option<&Font>) {
    let Some(pa) = f.find("TalkPA") else {
        return;
    };
    f.clear_added_of(pa);
    let w = f.nodes[pa].size.0;
    let lw = w - 20;
    let mut y = 0;
    for (i, (text, act, blocked)) in list.iter().enumerate() {
        let Some(text) = text else {
            continue;
        };
        let text = format!(
            "{}{}",
            super::station::ICON_OBJ,
            super::station::answer_text(text, *blocked)
        );
        let (h, ly, iy, lh) = match font {
            Some(ft) => super::station::row_geometry(ft, &text, lw),
            None => (24, 3, 5, 18),
        };
        // Подсветка строки под мышью: `Bm.FormGov2.2Line`; видна — [`hover`].
        let line = f.add_child(pa, Kind::Image, Rect::new(0, y, w, h), 2.0);
        let n = &mut f.nodes[line];
        n.name = format!("GovLine{i}");
        n.active = false;
        n.p.insert("Image".into(), "GI,Bm.FormGov2.2Line".into());
        // Копиями от левого верхнего угла, лишнее обрезано — не растянута.
        n.p.insert("KindX".into(), "LeftFill".into());
        n.p.insert("KindY".into(), "TopFill".into());
        let icon = f.add_child(pa, Kind::Image, Rect::new(12, y + iy, 14, 14), 1.0);
        f.nodes[icon]
            .p
            .insert("Image".into(), "GI,Bm.FormGov2.2Answer".into());
        let label = f.add_child(pa, Kind::Label, Rect::new(10, y + ly, lw, lh), 1.0);
        let n = &mut f.nodes[label];
        n.name = format!("GovAns{i}");
        n.text = vec![text];
        for (k, v) in [
            ("Font", super::settings::dialog_font()),
            ("TextColor", "0,0,0"),
            ("WordWrap", "True"),
            ("AlignX", "Left"),
            ("AlignY", "Top"),
            ("GovAct", act.name()),
        ] {
            n.p.insert(k.into(), v.into());
        }
        if let Act::Script(id) | Act::BailShip(id) = act {
            n.p.insert("GovId".into(), id.to_string());
        }
        if *blocked {
            n.p.insert("GovBlocked".into(), "True".into());
        }
        y += h;
    }
    // Прокрутка ответов — как у станции.
    let sig: String = list
        .iter()
        .filter_map(|(t, ..)| t.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    if !super::station::answers_scroll(f, pa, sig, y) {
        super::station::forget_mouse(f);
    }
    f.relayout();
    hover(f);
}

/// Подсветка строки ответа под мышью.
pub fn hover(f: &mut Form) {
    let Some(pa) = f.find("TalkPA") else {
        return;
    };
    let row = super::station::row_at(f, "GovLine");
    let mut changed = false;
    for n in f.nodes.iter_mut() {
        if n.added && n.parent == Some(pa) && n.name.starts_with("GovLine") {
            let on = row.as_deref() == Some(&n.name["GovLine".len()..]);
            changed |= n.active != on;
            n.active = on;
        }
    }
    // Выключенные элементы раскладка не ставит — после включения пересчитать.
    if changed {
        f.relayout();
    }
}

/// Действие ответа под мышью.
pub fn act_at(f: &Form) -> Option<Act> {
    let i = super::station::row_at(f, "GovLine")?;
    let pa = f.find("TalkPA")?;
    let name = format!("GovAns{i}");
    let n = f
        .nodes
        .iter()
        .find(|n| n.added && n.parent == Some(pa) && n.name == name)?;
    if n.p.contains_key("GovBlocked") {
        return None;
    }
    if n.p.get("GovAct").map(String::as_str) == Some("Script") {
        return n.p.get("GovId")?.parse().ok().map(Act::Script);
    }
    if n.p.get("GovAct").map(String::as_str) == Some("BailShip") {
        return n.p.get("GovId")?.parse().ok().map(Act::BailShip);
    }
    [
        Act::Ask,
        Act::Accept,
        Act::Think,
        Act::QuestClose,
        Act::Easy,
        Act::Hard,
        Act::Exit,
        Act::RobotTake,
        Act::RobotClose,
        Act::RobotRejectAll,
        Act::RejectYes,
        Act::RejectNo,
        Act::Support(1),
        Act::Support(2),
        Act::Support(3),
        Act::SurrenderNormal,
        Act::SurrenderPrison,
        Act::Bribe,
        Act::BribeYes,
        Act::BribeNo,
        Act::Map,
        Act::MapYes,
        Act::MapNo,
        Act::Bail,
        Act::BailNo,
        Act::GoToPrison,
        Act::PrisonContinue,
    ]
    .into_iter()
    .find(|a| n.p.get("GovAct").map(String::as_str) == Some(a.name()))
}
