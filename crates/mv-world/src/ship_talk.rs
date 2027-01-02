use crate::ai::fear;
use crate::ai::help::{self, HelpAnswer};
use crate::ai::items::current_wealth;
use crate::ai::power::{accepts_ransom, chance, chance_percent_with, hull_percent};
use crate::ai::relation::relation;
use crate::ai::view::*;
use crate::cmd::{Command, Reject};
use crate::model::*;
use crate::scripts::{DialogBuf, DialogChoice, flow::TalkCode, script_player};
use crate::speed::lerp_clamped;
use crate::talk::{Special, Window, prep_text, special_of, yellow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// «Уже договорились»: перемирие или вымогательство игрока за последние столько суток.
pub const PACT_DAYS: u32 = 30;

const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
const GOODS: [&str; 8] = [
    "Food",
    "Medicine",
    "Technics",
    "Luxury",
    "Minerals",
    "Alcohol",
    "Arms",
    "Narcotics",
];
const LEVELS: [&str; 5] = ["War", "Bad", "Normal", "Good", "Best"];
/// Категории корабля для `ShipType` и `ShipBadType`: транспорт 0 … пират клана 7.
const CATEGORIES: [&str; 8] = [
    "Transport",
    "Liner",
    "Diplomat",
    "Ranger",
    "Pirate",
    "Warrior",
    "Kling",
    "PirateClan",
];
/// Поля ситуационной фразы, которые проверяются; с другим полем определение пропускается.
pub const KNOWN: [&str; 92] = [
    "Text",
    "Priority",
    "AutoTalk",
    "Female",
    "CoalitionAlreadyDefeated",
    "DominatorsAlreadyDefeated",
    "FlyType",
    "ShipType",
    "Relations",
    "ShipRace",
    "PlayerRace",
    "ShipRaceIsPlayerRace",
    "InFear",
    "ShipBadFlyToShip",
    "ShipBadType",
    "ShipBadRace",
    "PlayerIsShipBad",
    "ShipFlyToPlayer",
    "PlayerFlyToShip",
    "ShipStatus",
    "PlayerStatus",
    "Goods",
    "ShipHaveGoods",
    "PlayerHaveGoods",
    "ShipGoodsTypeCnt",
    "PlayerGoodsTypeCnt",
    // Функции категорий.
    "PlayerRating",
    "RatingShipWithPlayer",
    "ShipRating",
    "PlayerStrength",
    "ShipStrength",
    "ShipStructure",
    "PlayerStructure",
    "ShipTurnBeforeEndOrder",
    "PlayerTurnBeforeEndOrder",
    "ShipBadTurnBeforeEndOrder",
    "StrengthShipWithPlayer",
    "PlayerRank",
    "ShipRank",
    "RankShipWithPlayer",
    // В данных есть отдельное поле, но в игре оба сравнения читают RankShipWithPlayer.
    "PirateRankShipWithPlayer",
    "PlayerPirateRank",
    "PlayerAttackGoodShip",
    "ShipMayScanPlayer",
    "KlingInCurStar",
    "PirateInCurStar",
    "ShipGoodsCnt",
    "PlayerGoodsCnt",
    // Последняя планета посадки `К`.
    "LastPlanetRace",
    "LastPlanetRelations",
    "LastPlanetGoodsSale",
    "LastPlanetGoodsBuy",
    "LastPlanetGoodsCnt",
    "LastPlanetIsHomePlanet",
    "LastPlanetRaceIsShipRace",
    "LastPlanetRaceIsPlayerRace",
    "LastPlanetEconomy",
    "LastPlanetGoverment",
    "LastPlanetInCurStar",
    "LastPlanetDistToShipInTurn",
    "RangerInCurStar",
    "TransportInCurStar",
    "WarriorInCurStar",
    // `FlyType = ToPlanet`.
    "ToPlanetRace",
    "ToPlanetRelations",
    "ToPlanetGoodsCnt",
    "ToPlanetGoodsSale",
    "ToPlanetGoodsBuy",
    "ToPlanetIsHomePlanet",
    "ToPlanetRaceIsShipRace",
    "ToPlanetRaceIsPlayerRace",
    "ToPlanetEconomy",
    "ToPlanetGoverment",
    "ToPlanetIsLastPlanet",
    "ToPlanetRaceIsLastPlanetRace",
    // `FlyType = ToStar`.
    "HomePlanetInToStar",
    "HomePlanetInCurStar",
    "KlingInToStar",
    "PirateInToStar",
    "RangerInToStar",
    "TransportInToStar",
    "WarriorInToStar",
    "ToStarControlByKling",
    "ToStarControlByPirates",
    "ToStarInBattle",
    "ItemType",
    "ShipNeedInItem",
    // `FlyType = ToShip`.
    "ToShipType",
    "ToShipRace",
    "ToShipInPlanet",
    "ToShipBad",
    "ToShipRelations",
];
/// Экономика и правление планеты по номеру (`ShipGreetings`, как у `GovGreetings`).
const ECONOMY: [&str; 3] = ["Agriculture", "Mixed", "Industrial"];
const GOVERNMENT: [&str; 5] = [
    "Anarchy",
    "Dictatorship",
    "Monarchy",
    "Republic",
    "Democracy",
];
const CATS: [&str; 6] = ["Zero", "Mini", "Small", "Average", "Big", "Huge"];
/// Поля «счёт кораблей вида в звезде `К`» и метки их видов.
const IN_CUR_STAR: [(&str, u8); 5] = [
    ("KlingInCurStar", LABEL_DOMINATOR),
    ("PirateInCurStar", LABEL_PIRATE),
    ("RangerInCurStar", LABEL_RANGER),
    ("TransportInCurStar", LABEL_TRANSPORT),
    ("WarriorInCurStar", LABEL_MILITARY),
];
/// То же для звезды цели прыжка (`FlyType = ToStar`, `<Вид>InToStar`).
const IN_TO_STAR: [(&str, u8); 5] = [
    ("KlingInToStar", LABEL_DOMINATOR),
    ("PirateInToStar", LABEL_PIRATE),
    ("RangerInToStar", LABEL_RANGER),
    ("TransportInToStar", LABEL_TRANSPORT),
    ("WarriorInToStar", LABEL_MILITARY),
];
/// Номера ситуационных фраз — `0 … CountShipGreetings − 1`.
const GREETINGS_MAX: u32 = 500;

/// Договор игрока с кораблём (перемирие или вымогательство) в сутки `day` — для «уже договорились».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkPact {
    pub ship: ShipId,
    pub player: ShipId,
    pub day: u32,
}

/// Действие строки-ответа.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ShipAct {
    /// «Выход»: разговор кончается.
    Exit,
    /// Серая строка — без действия.
    Blocked,
    /// «Отмена» торга или списка целей: приветствие и меню.
    Cancel,
    /// «Мир за деньги» и торг: дать сумму, меньше, больше.
    Truce,
    TruceSum,
    TruceLess,
    TruceMore,
    /// «Плати» и торг.
    Pay,
    PaySum,
    PayLess,
    PayMore,
    /// «Груз».
    Goods,
    /// «Атакуй <цель>».
    Attack(ShipId),
    /// «Атакуй вместе» и выбор цели из списка.
    Together,
    TogetherOn(ShipId),
    /// Ответ `answer` скрипта номер `script`.
    Script {
        script: usize,
        answer: u32,
        special: Special,
    },
    /// Торговля: вопрос, «к товарам», «прервать».
    Trade,
    TradeGo,
    TradeBreak,
    /// «Защити <цель>».
    Protect(ShipId),
    /// Напарничество: предложение и торг.
    Partner,
    PartnerOk,
    PartnerLess,
    PartnerMore,
    /// Команды напарнику: «ко мне», «садись», «прыгай», пирату — «атакуй»; «приказ всем» и «только тебе».
    Mate(crate::ship_deal::MateOrder),
    /// Пирату-напарнику: список целей «атакуй».
    MateTargets,
    /// Доминатору через интерком: «привет», «мир», «груз», «команда» (0…3) и запуск программы 6…11.
    DomSay(u8),
    DomProgram(usize),
    ForAll(crate::ship_deal::MateOrder),
    ForYou,
    /// «Сбрось груз», «финансы» и подарок, «расстаёмся».
    DropCargo,
    Finances,
    GiftOffer,
    GiftLess,
    GiftMore,
    GiftSend,
    Dismiss,
    DismissNo,
    DismissGood,
    DismissBad,
    OldHull(u8),
    OldHullNo,
    /// Строка вставки третьего блока скриптов.
    Inject(Box<crate::talk::third::Inject>),
    /// Ответ `n` окна оклика ИИ, открытого разговором.
    Hail(u8),
    /// Ответ своему дрону: приказ, «всем», настройки (коды — `drone::SEEK` и далее).
    Drone(u8),
    /// Военная поддержка флагмана.
    Support(crate::ship_support::Sup),
    /// Не стрелять по предметам из списка подбора игрока.
    PreserveItems,
    /// Обмен с другим игроком: предложить, согласиться, отказаться.
    Exchange,
    ExchangeYes,
    ExchangeNo,
    /// Помириться с другим игроком после случайного выстрела: предложить, согласиться.
    Peace,
    PeaceYes,
    /// Серая строка быстрого выхода (`AddDialogBlock` режима 1): без действия, но «закрыть» доступна.
    BlockedExit,
}

impl ShipAct {
    /// Ответ — только слова: скрипт или конец разговора, без сделок и приказов.
    pub(crate) fn only_words(&self) -> bool {
        matches!(
            self,
            Self::Exit | Self::Blocked | Self::BlockedExit | Self::Script { .. } | Self::Inject(_)
        )
    }
}

/// Строка-ответ: подпись и действие.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShipLine {
    pub text: String,
    pub act: ShipAct,
}

/// Открытый разговор игрока с кораблём `ship`: текст корабля, ответы, сумма торга; `scripted` — разговор скрипта
/// (после него сутки скриптов звезды заново не идут).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShipTalk {
    pub ship: ShipId,
    pub text: String,
    pub answers: Vec<ShipLine>,
    pub money: u32,
    pub scripted: bool,
    /// Открыт экран товаров с собеседником.
    pub trade: bool,
    /// Собеседник — планета: корабля нет, `ship` = 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planet: Option<PlanetId>,
    /// Собеседник — другой игрок: ни правил ИИ, ни скриптов и событий экрана.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub peer: bool,
}

/// Окно разговора для клиента (`ML.Talk`, как окно оклика `hail::HailView`): собеседник, портрет, вторая строка,
/// текст, подписи ответов (номер ответа — номер в списке).
#[derive(Clone, Debug, PartialEq)]
pub struct ShipTalkView {
    pub ship: ShipId,
    pub name: String,
    pub captain: String,
    pub kind_line: Option<String>,
    pub text: String,
    pub answers: Vec<String>,
    /// Серые строки (по порядку ответов).
    pub blocked: Vec<bool>,
    pub snaps: Vec<bool>,
    /// Кнопка закрытия и Esc выключены до появления ответа-выхода.
    pub close_disabled: bool,
    /// Экран товаров с собеседником, пока он открыт.
    pub trade: Option<crate::ship_deal::ShipTradeView>,
    /// Реплики собеседника на отказ торговли: нет места, нет денег; пусто — торговли нет.
    pub refusals: Vec<String>,
}

/// Уровень отношения 0 война … 4 отлично.
pub(crate) fn level(r: i32) -> usize {
    usize::from(crate::infoship::relation_level(r))
}

/// `Si[a, b](x)`: `x mod (b − a + 1) + a`.
fn si(a: u32, b: u32, x: u32) -> u32 {
    a + x % (b - a + 1)
}

/// Обычный корабль ИИ: рейнджер, транспорт, пират, военный.
pub(crate) fn ordinary(s: &Ship) -> bool {
    (1..=4).contains(&s.ship_type) && s.player.is_none() && !s.human
}

/// Женщина-пилот: человек, лицо 25…32, обычный корабль, не игрок.
pub(crate) fn female(s: &Ship) -> bool {
    s.race == 2 && (25..=32).contains(&s.ai.face) && ordinary(s)
}

/// Пират клана (не независимый).
fn clan_pirate(s: &Ship) -> bool {
    s.look.label == LABEL_PIRATE && s.look.pirate_kind != 0
}

/// Категория корабля: клановый пират — владелец 7 любого подвида; станция и транклюкатор — 0, как
/// транспорт.
fn category(s: &Ship) -> usize {
    match s.look.label {
        LABEL_TRANSPORT => usize::from(s.ai.sub_kind.min(2)),
        LABEL_PIRATE if s.owner == OWNER_PIRATES => 7,
        LABEL_PIRATE => 4,
        LABEL_MILITARY => 5,
        LABEL_DOMINATOR => 6,
        crate::drone::LABEL_TRANCLUCATOR => 0,
        _ if s.is_station() => 0,
        _ => 3,
    }
}

/// Список видов `v` поля фразы берёт категорию `c`: слова — подстрокой, пустое поле и `Any` — без условия; `clan` —
/// слово кланового пирата в этом поле. Независимому пирату везде нужно `Pirate`.
fn category_fits(v: &str, c: usize, clan: Option<&str>) -> bool {
    if v.is_empty() || v == "Any" {
        return true;
    }
    match c {
        7 => clan.is_some_and(|w| v.contains(w)),
        _ => v.contains(CATEGORIES[c]),
    }
}

/// Имя в списке поля; пустое поле или слово `Any` — без условия.
fn listed(f: Option<&str>, name: &str) -> bool {
    f.is_none_or(|v| {
        v.trim().is_empty() || v.split(',').any(|w| w.trim() == name || w.trim() == "Any")
    })
}

fn yes_no(f: Option<&str>, fact: bool) -> bool {
    match f {
        Some("Yes") => fact,
        Some("No") => !fact,
        _ => true,
    }
}

/// Поле с умолчанием «нет»: нет поля или любое слово, кроме `Yes` и `Any`, — только если
/// факта нет. Так у `InFear`, `ShipBadFlyToShip`, `ToPlanetIsLastPlanet`, `ToStarControlBy…` и `ToStarInBattle`.
fn yes_no_absent_no(f: Option<&str>, fact: bool) -> bool {
    match f {
        Some("Yes") => fact,
        Some("Any") => true,
        _ => !fact,
    }
}

fn race_name(r: i32) -> &'static str {
    usize::try_from(r)
        .ok()
        .and_then(|i| RACES.get(i))
        .copied()
        .unwrap_or("-")
}

/// Снять с `s` следование за `t` вместе с признаком «абсолютный»; под замком приказов скрипта приказ остаётся. `true` — следовал.
pub(crate) fn stop_following(s: &mut Ship, t: ShipId) -> bool {
    let followed = follows(s, t);
    if followed && s.ai.script_absolute == 0 {
        // «Состояние» приказа остаётся.
        s.order.clear();
        s.ai.absolute = false;
    }
    followed
}

/// Приказ корабля — следовать за `t`.
pub(crate) fn follows(s: &Ship, t: ShipId) -> bool {
    s.order.kind == OrderKind::Follow && s.order.obj == t
}

/// Показатели корабля пересчитаны событием суток — перемирием, узлами флагмана, отдачей груза:
/// скорость дня — с выходом двигателя после суточной прибавки и с признаком форсажа этого момента. У NPC признак начала
/// суток уже снят общей частью; остаётся только включённый сегодня — тогда скорость уже отмечена пересчитанной.
pub(crate) fn recalc_speed(s: &mut Ship) {
    if !s.ai.speed_recalc && !s.human && s.player.is_none() {
        s.afterburner = false;
    }
    s.ai.speed_recalc = true;
}

fn ordered_ship(s: &Ship) -> Option<ShipId> {
    match s.order.kind {
        OrderKind::Follow => Some(s.order.obj),
        OrderKind::Land if s.order.obj & OBJ_SHIP_BIT != 0 => Some(s.order.obj & !OBJ_SHIP_BIT),
        _ => None,
    }
}

/// Число видов товара в трюме.
fn goods_kinds(s: &Ship) -> usize {
    s.ai.cargo.iter().filter(|c| c.count > 0).count()
}

/// Категория 1…5 процента `p` по верхним границам `t` первых четырёх.
fn cat5(p: i64, t: [i64; 4]) -> usize {
    t.iter().position(|&x| p <= x).map_or(5, |i| i + 1)
}

/// Категория `c` в списке поля; `small` — слово вместо `Small` (`ShipStrength`: `Pirate`).
fn cat_listed(f: Option<&str>, c: usize, small: Option<&str>) -> bool {
    let name = match (c, small) {
        (2, Some(w)) => w,
        _ => CATS[c.min(5)],
    };
    listed(f, name)
}

/// Число в списке поля (0…9; 10 — слово `ten`: `Far` у суток, `Many` у счёта кораблей).
fn num_listed(f: Option<&str>, n: usize, ten: &str) -> bool {
    let w = if n >= 10 {
        ten.to_string()
    } else {
        n.to_string()
    };
    listed(f, &w)
}

/// Ближайшая из пяти меток: 1, если `d₁ < d₂`, иначе 2, если `d₂ < d₃`, … иначе 5
/// (при равенстве — больший).
fn nearest_class(x: i64, marks: [i64; 5]) -> usize {
    let d = marks.map(|m| (x - m).abs());
    (0..4).find(|&i| d[i] < d[i + 1]).map_or(5, |i| i + 1)
}

/// Класс количества товара: 0 — `Zero`; иначе метки `Round(З · k)`, `k` = 0,1; 0,5; 1; 1,5; 2 (`З` — запас галактики).
fn count_class(n: i64, stock: i32) -> usize {
    if n <= 0 {
        return 0;
    }
    let z = f64::from(stock);
    nearest_class(
        n,
        [0.1, 0.5, 1.0, 1.5, 2.0].map(|k| (z * k).round_ties_even() as i64),
    )
}

/// Класс цены: 0 — 0; иначе метки мин, `(мин + средняя) div 2`, средняя, `(средняя + макс) div 2`, макс.
fn price_class(p: i64, b: &crate::econ::Bound) -> usize {
    if p <= 0 {
        return 0;
    }
    let (lo, mid, hi) = (i64::from(b.min), i64::from(b.mid), i64::from(b.max));
    nearest_class(p, [lo, (lo + mid) / 2, mid, (mid + hi) / 2, hi])
}

/// Процент `Round(remap(…))`.
fn pct(v: f64, a: f64, b: f64) -> i64 {
    crate::econ::remap(v, a, b, 0.0, 100.0).round_ties_even() as i64
}

/// Состояние корпуса в процентах: прочность / размер корпуса.
fn structure(s: &Ship) -> Option<i64> {
    s.gear
        .equipment
        .iter()
        .find(|i| i.kind == crate::speed::HULL)
        .map(|h| pct(f64::from(h.hp), 0.0, f64::from(h.size)))
}

/// Товарные условия ситуационной фразы (`Goods` и поля «…Goods…»): без `Goods` товарные не проверяются; число видов
/// товара — всегда.
fn greeting_goods(d: &BTreeMap<String, String>, me: &Ship, k: &Ship) -> bool {
    let f = |name: &str| d.get(name).map(|s| s.trim());
    let kinds = |s: &Ship, key: &str| {
        f(key).is_none_or(|v| v.split(',').any(|w| w.trim() == goods_kinds(s).to_string()))
    };
    if !kinds(k, "ShipGoodsTypeCnt") || !kinds(me, "PlayerGoodsTypeCnt") {
        return false;
    }
    let Some(g) = f("Goods") else {
        return true;
    };
    let Some(g) = GOODS.iter().position(|x| *x == g) else {
        return false;
    };
    yes_no(f("ShipHaveGoods"), k.ai.cargo[g].count > 0)
        && yes_no(f("PlayerHaveGoods"), me.ai.cargo[g].count > 0)
}

/// Корабль в обычном космосе (не на планете, не у станции, не в гипере).
pub(crate) fn in_open_space(s: &Ship) -> bool {
    s.planet.is_none() && s.docked.is_none() && !s.hyper
}

impl World {
    /// Открыт ли у игрока разговор с кораблём (барьер суток).
    pub fn ship_talking(&self, player: PlayerId) -> bool {
        self.players
            .get(&player)
            .is_some_and(|p| p.ship_talk.is_some())
    }

    /// Окно разговора игрока с кораблём для клиента; разговора нет — `None`.
    pub fn ship_talk_view(&self, player: PlayerId) -> Option<ShipTalkView> {
        let p = self.players.get(&player)?;
        let t = p.ship_talk.as_ref()?;
        if let Some(pid) = t.planet {
            return self.planet_talk_view(p.ship, t, pid);
        }
        let k = self.ships.get(&t.ship)?;
        // В магазине — реплики собеседника на превышение места и денег.
        let refusals = if t.trade {
            let home = self.planets.get(&k.ai.home).map_or("", |p| p.name.as_str());
            ["Talk.Trade.NoSpace", "Talk.Trade.NoMoney"]
                .iter()
                .map(|key| {
                    prep_text(&self.talk_line(k, key))
                        .replace("<Ship>", &yellow(&k.name))
                        .replace("<FullShip>", &yellow(&self.card_name(k)))
                        .replace("<HomePlanet>", &yellow(home))
                })
                .collect()
        } else {
            Vec::new()
        };
        Some(ShipTalkView {
            ship: k.id,
            // Полное имя в две строки, как в оклике: «Дальнобойщик» / «Феникс»; дрон без своего имени —
            // «Транклюкатор-<номер>».
            name: self.talk_name(k),
            captain: self.captain_key(k),
            kind_line: self.talk_kind(k),
            text: self.script_links(&t.text),
            answers: (t.answers.iter())
                .map(|l| self.script_links(&l.text))
                .collect(),
            close_disabled: !self.can_close(p.ship, t),
            blocked: t
                .answers
                .iter()
                .map(|l| matches!(l.act, ShipAct::Blocked | ShipAct::BlockedExit))
                .collect(),
            snaps: Self::snaps(t),
            trade: if t.trade {
                self.ship_trade_view(p.ship, k.id)
            } else {
                None
            },
            refusals,
        })
    }

    fn planet_talk_view(&self, me: ShipId, t: &ShipTalk, pid: PlanetId) -> Option<ShipTalkView> {
        let p = self.planets.get(&pid)?;
        let line = |key: &str| self.lines_opt(key).unwrap_or_default();
        let name = if p.ai.main_pirate {
            p.name.clone()
        } else {
            format!("{}\r\n{}", line("Planet.Name"), p.name)
        };
        let say = self
            .lines_opt("Talk.PlanetSay")
            .unwrap_or_else(|| "<Name>".into());
        Some(ShipTalkView {
            ship: 0,
            name: say.replace("<Name>", &name),
            captain: self.planet_captain(p, me).unwrap_or_default(),
            kind_line: Some(line(&format!("Economy.Name.{}", p.econ.economy))),
            text: self.script_links(&t.text),
            answers: (t.answers.iter())
                .map(|l| self.script_links(&l.text))
                .collect(),
            close_disabled: !self.can_close(me, t),
            blocked: t
                .answers
                .iter()
                .map(|l| matches!(l.act, ShipAct::Blocked | ShipAct::BlockedExit))
                .collect(),
            snaps: Self::snaps(t),
            trade: None,
            refusals: Vec::new(),
        })
    }

    fn planet_captain(&self, p: &Planet, me: ShipId) -> Option<String> {
        let mine = self.ships.get(&me).map(|s| s.ai.face);
        let list = self.rules.faces.get(usize::try_from(p.owner).ok()?)?;
        let faces: Vec<i32> = (list.iter())
            .filter(|(n, roles)| roles.contains('L') && Some(*n) != mine)
            .map(|(n, _)| *n)
            .collect();
        let count = (faces.len() as i32 - 1).max(1);
        let face = faces.get(p.seed.rem_euclid(count) as usize)?;
        Some(format!("Bm.Captain.2{}{face}", race_name(p.owner)))
    }

    pub(crate) fn quick_exit(&self, me: ShipId, k: ShipId, act: &ShipAct) -> bool {
        match act {
            ShipAct::Exit | ShipAct::BlockedExit => true,
            ShipAct::Script { special, .. } => *special == Special::FastExit,
            ShipAct::Hail(n) => (self.hail_of_talk(me, k))
                .and_then(|h| self.hail_view(h))
                .is_none_or(|v| v.answers.get(usize::from(*n)).is_none_or(|a| !a.yes)),
            _ => false,
        }
    }

    /// Кнопка «закрыть» доступна: есть строка быстрого выхода или открыт сам экран военной поддержки либо настроек
    /// транклюкатора — и без такой строки.
    fn can_close(&self, me: ShipId, t: &ShipTalk) -> bool {
        use crate::ship_support::Sup;
        if t.peer {
            return true;
        }
        t.answers.iter().any(|l| match &l.act {
            // «Ask» — строка обычного меню, а не экрана поддержки.
            ShipAct::Support(s) => *s != Sup::Ask,
            ShipAct::Drone(n) => *n == crate::drone::ARRANGE,
            act => self.quick_exit(me, t.ship, act),
        })
    }

    /// Команды разговора с кораблём; `None` — команда не отсюда.
    pub(crate) fn ship_talk_command(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        cmd: &Command,
    ) -> Option<Result<(), Reject>> {
        let r = match cmd {
            Command::ShipTalk { ship } => self.ship_talk_open(player, sid, *ship),
            Command::ShipTalkClose => {
                if !self.ship_talking(player) {
                    return Some(Err(Reject::NoTalk));
                }
                self.ship_talk_end(player);
                Ok(())
            }
            Command::HailAnswer { answer } if self.ship_talking(player) => {
                self.step_open(sid);
                let r = self.ship_talk_answer(player, sid, *answer);
                self.step_close();
                r
            }
            Command::ShipTradeBuy { kind, count } => self.ship_trade_buy(player, *kind, *count),
            Command::ShipTradeSell { kind, count } => self.ship_trade_sell(player, *kind, *count),
            Command::ShipTradeClose => self.ship_trade_close(player),
            Command::ExchangePut { lot, count } => self.exchange_put(player, *lot, *count),
            Command::ExchangeMoney { money } => self.exchange_money(player, *money),
            Command::ExchangeOk { rev, ok } => self.exchange_ok(player, *rev, *ok),
            _ => return None,
        };
        // Перемирие из разговора — сутки следовавших заново сразу.
        self.flush_reruns();
        // Разговор кончился — следующий ждущий `Dialog`, затем оклик игрока скриптов разговором.
        if !self.ship_talking(player) {
            self.open_script_dialogs();
            self.hail_talks_open();
        }
        Some(r)
    }

    /// Открыть разговор: проверки, затем начало.
    fn ship_talk_open(&mut self, player: PlayerId, sid: ShipId, k: ShipId) -> Result<(), Reject> {
        if self.hail_waiting(player) {
            return Err(Reject::HailFirst);
        }
        let me = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let x = self.ships.get(&k).ok_or(Reject::NoTarget)?;
        if k == sid {
            return Err(Reject::OwnShip);
        }
        // Корабль другого игрока: за человека не отвечают ни правила ИИ, ни скрипты — свой разговор с обменом.
        let peer = self.player_of(k);
        // Террон «у звезды» — щелчком по ней: он в гипере на месте, а запреты разговора не проверяются.
        let at_star = !me.hyper && self.star_terron(me.star) == Some(k);
        // Корабль «без разговора» или общий запрет игрока. Напарника зовут и щелчком по значку, где
        // запреты не проверяются, а команда та же, — его щелчок по кораблю проверяет клиент.
        let mate = x.ai.partner == sid;
        if !at_star && !mate && (x.ai.no_talk || me.ai.talk_closed) {
            return Err(Reject::TalkImpossible);
        }
        if x.is_station() {
            return Err(Reject::TalkStation);
        }
        if me.hyper {
            return Err(Reject::InHyper);
        }
        if me.planet.is_some() || me.docked.is_some() {
            return Err(Reject::Landed);
        }
        if x.star != me.star || !(at_star || in_open_space(x)) {
            return Err(Reject::TargetAway);
        }
        let range = View::new(self).radar_range(me);
        if (me.x - x.x).hypot(me.y - x.y) > range {
            // `Help.TalkOutRange` у звезды не бывает.
            return Err(if at_star {
                Reject::TalkImpossible
            } else {
                Reject::OutOfRange
            });
        }
        // Доминатор под программой «отключение» не отвечает.
        if crate::dom_program::program_on(x) == Some(11) {
            return Err(Reject::TalkImpossible);
        }
        if let Some(other) = peer {
            if self.ship_talking(player) {
                self.ship_talk_end(player);
            }
            self.peer_talk_open(player, k, other);
            return Ok(());
        }
        let busy = self
            .players
            .iter()
            .any(|(id, p)| *id != player && p.ship_talk.as_ref().is_some_and(|t| t.ship == k));
        if busy {
            return Err(Reject::TalkBusy);
        }
        if self.ship_talking(player) {
            self.ship_talk_end(player);
        }
        // Лицо капитана — при первом показе портрета.
        self.pick_face(k, sid);
        let Some(talk) = self.talk_opened(sid, k) else {
            return Err(Reject::NoTarget);
        };
        self.set_ship_talk(player, talk);
        Ok(())
    }

    /// Показать разговор; его код попросил другой экран (`FormChange`) — окно сразу закрывается обычным концом.
    pub(crate) fn set_ship_talk(&mut self, player: PlayerId, talk: ShipTalk) {
        let leave = std::mem::take(&mut self.script_flow.leave_talk);
        // Разговор, начатый скриптом, показывает портрет так же, как начатый щелчком: без лица окно
        // рейнджера, который сам просится в напарники, было без портрета.
        if talk.planet.is_none()
            && let Some(sid) = self.players.get(&player).map(|p| p.ship)
        {
            self.pick_face(talk.ship, sid);
        }
        if let Some(p) = self.players.get_mut(&player) {
            p.ship_talk = Some(talk);
        }
        if leave {
            self.ship_talk_end(player);
        }
    }

    /// Код разговора вида `code` на время `f`.
    pub(crate) fn with_talk_code<T>(
        &mut self,
        code: TalkCode,
        f: impl FnOnce(&mut World) -> T,
    ) -> T {
        let old = std::mem::replace(&mut self.script_flow.talk_code, code);
        let r = f(self);
        self.script_flow.talk_code = old;
        r
    }

    /// Диалог `Dialog(n, место)` поставил реплику — окно открывается: 24, затем её код.
    pub(crate) fn dialog_opened(
        &mut self,
        me: ShipId,
        c: crate::scripts::ship_dialog::DialogCall,
        reply: i32,
    ) -> Option<ShipTalk> {
        let k = c.ship;
        self.script_flow.leave_talk = false;
        self.script_flow.planet_talk = c.planet.is_some();
        self.talk_partner = k;
        self.talk_form_events(me, k, true);
        if c.planet.is_none() && !self.ships.contains_key(&k) {
            self.talk_partner = 0;
            return None;
        }
        let mut t = self.ship_script_reply(me, c.script, k, reply);
        t.planet = c.planet;
        Some(t)
    }

    /// Окно разговора с `k` открывается, как по щелчку: 24 — до сборки «вход», затем сборка.
    /// `None` — код события убрал собеседника.
    pub(crate) fn talk_opened(&mut self, me: ShipId, k: ShipId) -> Option<ShipTalk> {
        self.script_flow.leave_talk = false;
        self.talk_partner = k;
        self.talk_form_events(me, k, true);
        if !self.ships.contains_key(&k) {
            self.talk_partner = 0;
            return None;
        }
        Some(self.with_talk_code(TalkCode::Space, |w| w.ship_talk_start(me, k)))
    }

    /// Конец разговора: закрыть; после не скриптового — сутки скриптов звезды игрока заново.
    /// Просьба кода ответа закрыть окно (`FormChange`) этим исполнена и на следующий разговор не переходит.
    pub(crate) fn ship_talk_end(&mut self, player: PlayerId) {
        self.with_talk_code(TalkCode::None, |w| w.ship_talk_close(player));
        self.script_flow.leave_talk = false;
        if let Some(me) = self.players.get(&player).map(|p| p.ship) {
            self.dialog_closed(me);
        }
    }

    fn ship_talk_close(&mut self, player: PlayerId) {
        let Some(p) = self.players.get_mut(&player) else {
            return;
        };
        let Some(t) = p.ship_talk.take() else {
            return;
        };
        let sid = p.ship;
        if t.peer {
            self.exchange_refuse(player);
            self.exchange_drop(player);
            return;
        }
        // До событий закрытия собеседник — ещё свой, хотя другой игрок мог заговорить позже.
        self.talk_partner = t.ship;
        // Закрыт прямо из торговли: рынок закрыт, окно разговора показано снова.
        if t.trade {
            self.trade_form_events(sid, t.ship, false);
        }
        let keller = self.script_speaker == Some(sid);
        if keller {
            self.script_speaker = None;
        }
        // Разговор с доминатором через интерком — интерком −1.
        self.intercom_spend(sid, t.ship);
        // Окно оклика ИИ: `TalkByAI() = 1` — без события 31 и без суток
        // скриптов заново; закрыто без ответа — `Esc` («нет»). Ответ закрывает окно сам (`World::hail_answer`).
        if self.hail_talk == Some(sid) {
            self.talk_partner = 0;
            self.hail_talk = None;
            let left = self.hail_esc(sid, t.ship);
            self.hail_form_close(sid, t.ship);
            if let Some(h) = left {
                self.hail_told(&h);
            }
            return;
        }
        // Конец разговора по порядку: 31 — разговор начал игрок или
        // `Dialog`; собеседник сброшен; сутки скриптов звезды, если вёл не скрипт; уход с экрана — 25.
        if !keller && t.planet.is_none() {
            use crate::scripts::{REF_SHIP, events::ON_PLAYER_TALKED_WITH_SHIP};
            let none = mv_script::Value::Dword(0);
            let o1 = mv_script::Value::Dword(REF_SHIP | t.ship);
            self.ship_note(sid, ON_PLAYER_TALKED_WITH_SHIP, o1, none, 0);
        }
        self.talk_partner = 0;
        if !t.scripted
            && let Some(star) = self.ships.get(&sid).map(|s| s.star)
        {
            self.scripts_star_again(star);
        }
        self.talk_form_events(sid, t.ship, false);
    }

    /// Перед расчётом дня — открытые разговоры закрываются (не ответил к таймеру — «выход»), кроме разговора корабля
    /// `keep`.
    pub(crate) fn ship_talks_close_all(&mut self, keep: Option<ShipId>) {
        let open: Vec<PlayerId> = self
            .players
            .iter()
            .filter(|(_, p)| p.ship_talk.is_some() && keep != Some(p.ship))
            .map(|(id, _)| *id)
            .collect();
        for p in open {
            self.ship_talk_end(p);
        }
        // Об этих окнах сервер узнаёт сам, по дню.
        self.exchange_news.clear();
    }

    // ---------------------------------------------------------------- тексты

    /// Вариант ключа: ключ, затем ключ + число найденных (нет ключа — сначала ключ0), до 10 вариантов;
    /// выбор `Si[0, n − 1]((N + зерно говорящего) div 10)`.
    pub(crate) fn variant(&self, key: &str, seed: u32) -> Option<String> {
        let first = self
            .lines_opt(key)
            .or_else(|| self.lines_opt(&format!("{key}0")))?;
        let mut found = vec![first];
        while found.len() < 10 {
            match self.lines_opt(&format!("{key}{}", found.len())) {
                Some(t) => found.push(t),
                None => break,
            }
        }
        let x = self.day.wrapping_add(seed) / self.rules.balance.bargaining.variant_days;
        Some(found[si(0, found.len() as u32 - 1, x) as usize].clone())
    }

    pub(crate) fn talk_line(&self, k: &Ship, key: &str) -> String {
        self.talk_variant(k, key, k.seed)
    }

    // Ветка определяется собеседником, а вариант — говорящим.
    fn talk_variant(&self, k: &Ship, key: &str, speaker_seed: u32) -> String {
        let branch = if clan_pirate(k) && ordinary(k) {
            "Talk.PirateClan."
        } else if female(k) {
            "Talk.Female."
        } else {
            "Talk."
        };
        let key = key.replacen("Talk.", branch, 1);
        self.variant(&key, speaker_seed)
            .unwrap_or_else(|| format!("String: {key} is unavailable"))
    }

    /// Подстановки: имена жёлтым; `<TalkShip>` — `talk_ship`. Разговор по щелчку: за именами
    /// кораблей звезды игрока — ссылка-значок.
    pub(crate) fn talk_fill(&self, me: &Ship, k: &Ship, talk_ship: &str, text: &str) -> String {
        self.fill_greeting(me, k, talk_ship, text, false)
    }

    pub(crate) fn fill_greeting(
        &self,
        me: &Ship,
        k: &Ship,
        talk_ship: &str,
        text: &str,
        radio: bool,
    ) -> String {
        let linked = |s: &Ship, text: String| {
            if radio {
                text
            } else {
                format!("{text}{}", crate::talk::ship_link(me, s))
            }
        };
        let name = |s: &Ship| linked(s, s.name.clone());
        // `<Full…>` — вид и имя.
        let full = |s: &Ship| linked(s, self.card_name(s));
        let star = self
            .stars
            .get(&k.star)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let enemy = self
            .ships
            .get(&k.ai.enemy)
            .filter(|_| k.ai.enemy != 0)
            .map(|e| (name(e), full(e)));
        let ship = name(k);
        let mut t = prep_text(text)
            .replace("<Player>", &yellow(&me.name))
            .replace("<TalkShip>", &yellow(talk_ship))
            .replace("<Ship>", &yellow(&ship))
            .replace("<FullShip>", &yellow(&full(k)))
            .replace("<CurStar>", &yellow(&star));
        // В обычной реплике только имя. В ситуационной
        // подстановка со ссылкой уже выполнена в match_greeting.
        if let Some(home) = self.planets.get(&k.ai.home) {
            t = t.replace("<HomePlanet>", &yellow(&home.name));
        }
        if let Some((e, full)) = enemy {
            t = t
                .replace("<ShipBad>", &yellow(&e))
                .replace("<FullShipBad>", &yellow(&full));
        }
        t
    }

    /// Реплика корабля `k` по ключу `Talk.*` с подстановками (`<TalkShip>` — игрок).
    pub(crate) fn ship_says(&self, me: &Ship, k: &Ship, key: &str) -> String {
        let t = self.talk_line(k, key);
        self.talk_fill(me, k, &me.name, &t)
    }

    /// Отказы поддержки читает игрок, но произносит флагман.
    pub(crate) fn support_refusal_text(&self, me: &Ship, k: &Ship, key: &str) -> String {
        let t = self.talk_variant(k, key, me.seed);
        self.talk_fill(me, k, &me.name, &t)
    }

    /// Реплика игрока по ключу `Talk.*` (ветка собеседника, `<TalkShip>` — собеседник).
    pub(crate) fn player_says(&self, me: &Ship, k: &Ship, key: &str) -> String {
        let t = self.talk_variant(k, key, me.seed);
        // «Я, благородный рейнджер <Ship>» и <HomePlanet> относятся к говорящему,
        // а не к кораблю, от которого зависит ветка словаря.
        self.fill_greeting(me, me, &k.name, &t, true)
    }

    // ---------------------------------------------------------------- начало и приветствие

    /// Скрипт и состояние корабля `k` под скриптом.
    pub(crate) fn script_of(&self, k: ShipId) -> Option<(usize, i32)> {
        self.ai
            .scripts
            .scripts
            .iter()
            .enumerate()
            .find_map(|(i, r)| {
                r.ships
                    .iter()
                    .find(|s| s.ship == k && s.state >= 0)
                    .map(|s| (i, s.state))
            })
    }

    /// Корабль скрипта с непустым текстом состояния — в счёт
    /// кораблей вида не идёт.
    pub(crate) fn script_text_set(&self, k: ShipId) -> bool {
        self.ai
            .scripts
            .scripts
            .iter()
            .any(|r| r.ships.iter().any(|s| s.ship == k && !s.text.is_empty()))
    }

    /// «Своя фракция» корабля скрипта: текст состояния в списке кораблей скрипта не пуст
    /// и не начинается с `SubFaction`.
    pub(crate) fn own_script_faction(&self, k: ShipId) -> bool {
        self.ai.scripts.scripts.iter().any(|r| {
            r.ships
                .iter()
                .any(|s| s.ship == k && !s.text.is_empty() && !s.text.starts_with("SubFaction"))
        })
    }

    /// Текст «своей фракции» корабля `k` ([`Self::own_script_faction`]); нет её — `None`.
    pub(crate) fn own_faction_text(&self, k: ShipId) -> Option<&str> {
        self.script_state_text(k)
            .filter(|t| !t.starts_with("SubFaction"))
    }

    /// «Названная фракция» корабля `k` — для имени, цвета и эмблемы: любой текст, кроме пустого и
    /// ровно `SubFactionFixedStanding`.
    pub(crate) fn ship_faction_name(&self, k: ShipId) -> Option<&str> {
        self.script_state_text(k)
            .filter(|t| *t != "SubFactionFixedStanding")
    }

    /// Ключ портрета собеседника `k` без суффикса: корабль скрипта с текстом
    /// состояния — `2<текст><лицо>`, если есть обе картинки (`…i` и `…a`); транклюкатор; доминатор — серия и `B` у босса,
    /// `N` у прочих; иначе — раса пилота и лицо.
    pub(crate) fn captain_key(&self, k: &Ship) -> String {
        let face = k.ai.face;
        if let Some(text) = self.script_state_text(k.id) {
            let key = format!("Bm.Captain.2{text}{face}");
            if ["i", "a"]
                .iter()
                .all(|e| self.resource_keys.contains(&format!("{key}{e}")))
            {
                return key;
            }
        }
        if k.look.label == crate::drone::LABEL_TRANCLUCATOR {
            return if face < 0 {
                "Bm.Captain.2Tranclucator".into()
            } else {
                format!("Bm.Captain.2Tranclucator{face}")
            };
        }
        if k.look.label == LABEL_DOMINATOR
            && let Some((kind, series)) = k.look.dominator
            && let Some(name) = crate::talk::chameleon::SERIES.get(usize::from(series))
        {
            return format!("Bm.Captain.2{name}{}", if kind == 0 { "B" } else { "N" });
        }
        format!("Bm.Captain.2{}{face}", race_name(k.race))
    }

    /// Поле «текст или диалог» состояния `state` скрипта `i`.
    fn state_text(&self, i: usize, state: i32) -> Option<String> {
        let file = &self.ai.scripts.scripts.get(i)?.file;
        let code = self.script_code.get(file)?;
        let s = code.file.states.get(usize::try_from(state).ok()?)?;
        Some(s.text.clone())
    }

    /// Сборка «вход» разговора, открытого игроком или кодом скрипта `Dialog(корабль)`.
    pub(crate) fn ship_talk_start(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        self.talk_start(me, k, None)
    }

    /// Сборка «вход»: у оклика ИИ (`World::hail_talk`) — текст и ответы оклика вместо
    /// приветствия и меню.
    pub(crate) fn talk_start(
        &mut self,
        me: ShipId,
        k: ShipId,
        previous: Option<String>,
    ) -> ShipTalk {
        self.talk_partner = k;
        self.script_flow.planet_talk = false;
        // У гостя — только код состояния скриптов модов, от его имени.
        self.as_speaker(me, |w, mods| w.talk_start_by(me, k, previous, mods))
    }

    fn talk_start_by(
        &mut self,
        me: ShipId,
        k: ShipId,
        previous: Option<String>,
        mods_only: bool,
    ) -> ShipTalk {
        // «Вход»: прежние правила `AddDialogBlock` сняты.
        self.blocks_clear(me);
        if script_player(self) == Some(me)
            && let Some((i, state)) = self.script_of(k)
            && self.script_heard(i, me, mods_only)
            && let Some(text) = self.state_text(i, state)
            && !text.trim().is_empty()
        {
            let file = self.ai.scripts.scripts[i].file.clone();
            let code = self.script_code.get(&file).cloned();
            let dialog = code.as_ref().and_then(|c| {
                let d = c
                    .file
                    .dialogs
                    .iter()
                    .position(|d| d.name.eq_ignore_ascii_case(text.trim()))?;
                c.dialogs.get(d).cloned().map(|code| (d, code))
            });
            if let Some((d, dcode)) = dialog {
                self.last_dialog.insert(i, d);
                let buf = self
                    .run_block(i, &dcode, k, Some(DialogBuf::default()))
                    .unwrap_or_default();
                if buf.reply >= 0 {
                    return self.ship_script_reply(me, i, k, buf.reply);
                }
                // Диалог состояния без реплики — приветствие (у оклика — текст оклика) и только встроенные ответы, без
                // третьего блока.
                let text = previous.unwrap_or_else(|| self.entry_text(me, k));
                let mut t = self.base_menu(me, k, text);
                self.block_ship_lines(me, k, &mut t.answers);
                self.script_flow.ruled = true;
                return t;
            } else {
                match mv_script::lang::compile(&text) {
                    Ok(c) => {
                        let buf = self
                            .run_block(i, &c, k, Some(DialogBuf::default()))
                            .unwrap_or_default();
                        // Код состояния: поставил реплику — сразу разговор скрипта, нет —
                        // третий блок и меню под его текстом.
                        if buf.reply >= 0 {
                            return self.ship_script_reply(me, i, k, buf.reply);
                        }
                        if !buf.text.is_empty() {
                            return self.ship_menu3(me, k, buf.text, false);
                        }
                    }
                    Err(e) => self
                        .script_log
                        .push(format!("разговор с {k}: текст состояния не собрался: {e}")),
                }
            }
        }
        let text = previous.unwrap_or_else(|| self.entry_text(me, k));
        self.ship_menu3(me, k, text, false)
    }

    /// Приветствие корабля `k` игроку `me`. Фраза группы освобождения тянет генератор группы — поэтому `&mut`.
    pub(crate) fn ship_greeting(&mut self, me: ShipId, k: ShipId) -> String {
        // Ответ маскировки игрока для фраз разговора (событие 17, `cloak.rs`).
        if let Some(star) = self.ships.get(&me).map(|s| s.star) {
            self.chameleon_events(star, Some((me, k)));
        }
        let group = self.group_greeting(me, k);
        let mut refresh = false;
        let text = self.greeting_text(me, k, group, &mut refresh);
        if refresh {
            self.recount_rating();
        }
        text
    }

    /// Ветка приветствия обычного корабля при маскировке игрока: ключ `…<Вид>ChameleonWar` /
    /// `…<Вид>Chameleon` или `None` — маскировка не при чём.
    fn chameleon_key(&self, i: &Ship, s: &Ship, lvl: usize, kind: &str) -> Option<String> {
        if !i.look.chameleon {
            return None;
        }
        let pirate = s.look.label == LABEL_PIRATE;
        if pirate && lvl < 2 {
            Some(format!("{kind}ChameleonWar"))
        } else if pirate || crate::cloak::on_ordinary(self, i, s) {
            Some(format!("{kind}Chameleon"))
        } else {
            None
        }
    }

    /// Фраза группы освобождения: обычный корабль `k` (не напарник, маскировка игрока не при чём) в группе с
    /// шага маршрута 1 и дальше, уровень к игроку выше «войны». До дня сбора — `ShipGreetings.Group.
    /// WarriorLiberatorBefore`, после — `…After`; генератор группы тянет `I[100, 1000]` (состояние группы меняется),
    /// вариант — `Si[0, n − 1]((N + тяга) div 10)`; `<StarEnemy>` — звезда цели, `<Date>` — дата сбора, жёлтым. Пустая
    /// фраза — `None` (тяга всё равно сделана).
    fn group_greeting(&mut self, me: ShipId, k: ShipId) -> Option<String> {
        let (i, s) = (self.ships.get(&me)?, self.ships.get(&k)?);
        if female(s) || !ordinary(s) || s.ai.partner == i.id || s.ai.group_step < 1 {
            return None;
        }
        let lvl = level(relation(&View::new(self), s, i));
        let kind = crate::hail::sender_kind(s);
        if lvl == 0 || self.chameleon_key(i, s, lvl, kind).is_some() {
            return None;
        }
        let g = self.ai.groups.iter().position(|g| g.ships.contains(&k))?;
        let group = &mut self.ai.groups[g];
        let mut rng = crate::ai::rng::ShipRng(group.rng);
        let x = rng.int(100, 1000) as u32;
        group.rng = rng.0;
        let gather = group
            .route
            .iter()
            .find(|p| p.wait_day > 0)
            .map_or(0, |p| p.wait_day);
        let target = group.route.last().map_or(0, |p| p.obj);
        let when = if (self.day as i32) < gather {
            "Before"
        } else {
            "After"
        };
        let text = self.variant(&format!("ShipGreetings.Group.WarriorLiberator{when}"), x)?;
        let text = text
            .replace("<StarEnemy>", &yellow(&self.star_name(target)))
            .replace("<Date>", &yellow(&self.date_text(i64::from(gather))));
        (!text.trim().is_empty()).then_some(text)
    }

    /// Текст приветствия; `group` — готовая фраза группы освобождения.
    fn greeting_text(
        &self,
        me: ShipId,
        k: ShipId,
        group: Option<String>,
        refresh: &mut bool,
    ) -> String {
        let (Some(i), Some(s)) = (self.ships.get(&me), self.ships.get(&k)) else {
            return String::new();
        };
        let v = View::new(self);
        let lv = level(relation(&v, s, i));
        let lvl = LEVELS[lv];
        let partner = s.ai.partner == i.id;
        let masked = i.look.chameleon;
        let std = |key: &str| {
            self.variant(&format!("ShipGreetings.Standart.{key}"), s.seed)
                .unwrap_or_default()
        };
        let text = if s.ship_type == 5 {
            self.talk_line(s, "Talk.Tranclucator.Greeting")
        } else if female(s) {
            if partner {
                std(if masked {
                    "FemalePartnerChameleon"
                } else {
                    "FemalePartner"
                })
            } else if masked {
                std(if lv < 2 {
                    "FemaleChameleonWar"
                } else {
                    "FemaleChameleon"
                })
            } else {
                self.situational(&v, i, s, refresh, false)
                    .unwrap_or_else(|| std(&format!("Female{lvl}")))
            }
        } else if ordinary(s) {
            let kind = crate::hail::sender_kind(s);
            if partner {
                if masked && s.look.label != LABEL_PIRATE {
                    std(&format!("{kind}PartnerChameleon"))
                } else {
                    std(&format!("{kind}Partner"))
                }
            } else if let Some(key) = self.chameleon_key(i, s, lv, kind) {
                std(&key)
            } else if let Some(g) = group {
                g
            } else {
                self.situational(&v, i, s, refresh, false)
                    .unwrap_or_else(|| std(&format!("{kind}{lvl}")))
            }
        } else if s.look.label == LABEL_DOMINATOR {
            self.dom_greeting(i, s)
        } else {
            "no greeting".into()
        };
        self.talk_fill(i, s, &i.name, &text)
    }

    /// Эфир в подготовленных сутках звезды.
    /// Это вторая часть поля 45. Окно разговора и срок требования она не меняет.
    pub(crate) fn radio_greetings(&mut self, star: StarId) {
        let ready = |p: &Player| p.silent_days > 5 && !p.autopilot;
        if !self
            .players
            .values()
            .any(|p| ready(p) && self.ships.get(&p.ship).is_some_and(|s| s.star == star))
        {
            return;
        }
        let mut refresh = false;
        let mut messages = Vec::new();
        let v = View::new(self);
        for p in self.players.values().filter(|p| ready(p)) {
            // Запрет разговора у корабля игрока или у говорящего — реплики нет, счётчик не тронут.
            let Some(me) =
                (v.ship(p.ship)).filter(|s| s.star == star && v.in_space(s) && !s.ai.no_talk)
            else {
                continue;
            };
            for &id in v.ships_in(star).iter().rev() {
                let Some(k) = v.ship(id) else { continue };
                if !ordinary(k)
                    || k.ai.no_talk
                    || k.order.kind == OrderKind::None
                    || !v.in_space(k)
                    || (k.seed.wrapping_mul(self.day) as i32) % 7 != 0
                    || crate::path::dist((k.x, k.y), (me.x, me.y)) >= self.radar_dist(k)
                    || self.ai.groups.iter().any(|g| g.ships.contains(&id))
                    || self.ai.script_ships.iter().any(|b| b.ship == id)
                    || self.script_state_order(id).is_some()
                {
                    continue;
                }
                let Some(text) = self.situational(&v, me, k, &mut refresh, true) else {
                    continue;
                };
                let text = self.fill_greeting(me, k, &me.name, &text, true);
                if text.trim().is_empty() {
                    continue;
                }
                messages.push((
                    p.id,
                    me.id,
                    k.id,
                    format!("{}\r\n \r\n{text}", yellow(&self.full_ship_name(k.id))),
                ));
                break;
            }
        }
        if refresh {
            self.recount_rating();
        }
        for (player, me, from, text) in messages {
            if let Some(i) = self.upsert_message(me, "", 1, self.day as i32, text) {
                self.message_targets(me, i, [from, 0, 0], [0; 3], 0);
                self.players.get_mut(&player).unwrap().silent_days = 0;
            }
        }
    }

    /// Ситуационная фраза `ShipGreetings.<номер>`: обход с перемешиванием и стартом от зерна и дня, поединок
    /// приоритетов, фильтры; итог — последняя принятая фраза.
    fn situational(
        &self,
        v: &View,
        me: &Ship,
        k: &Ship,
        refresh: &mut bool,
        radio: bool,
    ) -> Option<String> {
        if k.ai.partner == me.id || me.look.chameleon || self.own_script_faction(k.id) {
            return None;
        }
        let defs: Vec<BTreeMap<String, String>> = (0..GREETINGS_MAX)
            .filter_map(|n| self.greeting_def(n))
            .collect();
        if defs.is_empty() {
            return None;
        }
        let l = defs.len() as u32 - 1;
        let z = k.seed;
        let n = self.day;
        let mut order: Vec<usize> = (0..defs.len()).collect();
        for i in 0..=l / 2 {
            let j = si(0, l, z.wrapping_add(7u32.wrapping_mul(i)));
            order.swap(i as usize, j as usize);
        }
        let x = (z.wrapping_mul(n) as i32 / self.rules.balance.bargaining.greeting_period) as u32;
        let mut e = si(0, l, x);
        let mut best_prio = 0i64;
        let mut best = None;
        for _ in 0..=l {
            e += 1;
            if e > l {
                e = 0;
            }
            let d = &defs[order[e as usize]];
            let prio = d
                .get("Priority")
                .and_then(|p| p.trim().parse::<i64>().ok())
                .unwrap_or(self.rules.balance.bargaining.default_priority);
            if best_prio > 0 {
                let a =
                    z.wrapping_add(e.wrapping_mul(n / self.rules.balance.bargaining.weight_period));
                let b = z.wrapping_add(
                    e.wrapping_mul(n / self.rules.balance.bargaining.weight_period)
                        .wrapping_mul(3),
                );
                if prio * i64::from(si(1, 100, a)) < best_prio * i64::from(si(1, 100, b)) {
                    continue;
                }
            }
            if let Some(t) = self.match_greeting(v, me, k, d, refresh, radio) {
                best_prio = prio;
                best = Some(t);
                if best_prio >= self.rules.balance.bargaining.final_priority {
                    break;
                }
            }
        }
        best
    }

    /// Поля определения `ShipGreetings.<n>` (текст — под `Text`, части `Text:k` склеены); нет блока — `None`.
    fn greeting_def(&self, n: u32) -> Option<BTreeMap<String, String>> {
        let prefix = format!("ShipGreetings.{n}.");
        let mut out = BTreeMap::new();
        for (key, val) in self.ai.texts.range(prefix.clone()..) {
            let Some(field) = key.strip_prefix(&prefix) else {
                break;
            };
            let field = field.split(':').next().unwrap_or(field);
            if field != "Text" {
                out.insert(field.to_string(), val.clone());
            }
        }
        if out.is_empty() {
            return None;
        }
        out.insert("Text".into(), self.lines(&format!("{prefix}Text")));
        Some(out)
    }

    /// Определение подходит: текст с подстановками `FlyType`; иначе `None`.
    /// Ответы, после которых список остаётся на месте ([`ShipTalkView::snaps`]).
    fn snaps(t: &ShipTalk) -> Vec<bool> {
        (t.answers.iter())
            .map(|l| match &l.act {
                ShipAct::Script { special, .. } => *special == Special::Snap,
                ShipAct::Inject(i) => i.keeps_scroll(),
                ShipAct::Drone(n) => crate::drone::shows_options(*n),
                _ => false,
            })
            .collect()
    }

    fn match_greeting(
        &self,
        v: &View,
        me: &Ship,
        k: &Ship,
        d: &BTreeMap<String, String>,
        refresh: &mut bool,
        radio: bool,
    ) -> Option<String> {
        if d.keys().any(|f| !KNOWN.contains(&f.as_str())) {
            return None;
        }
        let f = |name: &str| d.get(name).map(|s| s.trim());
        let turn = |i: usize| self.ai.boss_turns.get(i).copied().unwrap_or(0);
        let enemy = self.ships.get(&k.ai.enemy).filter(|_| k.ai.enemy != 0);
        let chasing =
            enemy.is_some_and(|e| e.star == k.star && in_open_space(e) && follows(e, k.id));
        let ok = (f("Female") == Some("Yes")) == female(k)
            && yes_no(f("CoalitionAlreadyDefeated"), turn(13) != 0)
            && yes_no(
                f("DominatorsAlreadyDefeated"),
                turn(8) != 0 && turn(9) != 0 && turn(10) != 0,
            )
            && match f("AutoTalk") {
                Some("Any") => true,
                None | Some("No") => !radio,
                _ => radio,
            }
            && f("ShipType").is_none_or(|t| category_fits(t, category(k), Some("Pirat")))
            && listed(f("Relations"), LEVELS[level(relation(v, k, me))])
            && listed(f("ShipRace"), race_name(k.race))
            && listed(f("PlayerRace"), race_name(me.race))
            && yes_no(f("ShipRaceIsPlayerRace"), k.race == me.race)
            && yes_no_absent_no(f("InFear"), k.ai.in_fear)
            && yes_no_absent_no(f("ShipBadFlyToShip"), chasing)
            // Врага нет — его вид и раса не проверяются.
            && enemy.is_none_or(|e| {
                f("ShipBadType")
                    .is_none_or(|t| category_fits(t, category(e), Some("PirateClan")))
                    && listed(f("ShipBadRace"), race_name(e.race))
            })
            && yes_no(f("PlayerIsShipBad"), k.ai.enemy == me.id)
            && yes_no(f("ShipFlyToPlayer"), follows(k, me.id))
            && yes_no(f("PlayerFlyToShip"), follows(me, k.id))
            && (k.look.label != LABEL_RANGER
                || listed(f("ShipStatus"), crate::gov::main_career(k)))
            && listed(f("PlayerStatus"), crate::gov::main_career(me))
            && greeting_goods(d, me, k)
            && self.greeting_cats(v, me, k, enemy, d, refresh);
        if !ok {
            return None;
        }
        let mut text = f("Text").unwrap_or("").to_string();
        if f("PlayerAttackGoodShip").is_some() {
            let good = self.attacked_friend(v, me, k);
            if !yes_no(f("PlayerAttackGoodShip"), good.is_some()) {
                return None;
            }
            if let Some(x) = good {
                let link = if radio {
                    String::new()
                } else {
                    crate::talk::ship_link(me, x)
                };
                // Без цвета: имя того же цвета, что реплика.
                let name = format!("{}{link}", self.card_name(x));
                text = text.replace("<FullShipGood>", &name);
            }
        }
        let planet_name = |p: &Planet| {
            if radio {
                yellow(&p.name)
            } else {
                yellow(&format!("{}{}", p.name, crate::talk::planet_link(me, p)))
            }
        };
        let star_name = |p: &Planet| {
            self.stars
                .get(&p.star)
                .map_or_else(String::new, |s| yellow(&s.name))
        };
        // `LastPlanetRace` — ключ группы: без него метки последней планеты остаются в тексте.
        if let Some(lp) = f("LastPlanetRace").and_then(|_| self.greeting_last_planet(k)) {
            text = text
                .replace("<LastPlanet>", &planet_name(lp))
                .replace("<LastPlanetStar>", &star_name(lp));
            if let Some(g) = f("Goods").and_then(|g| GOODS.iter().position(|x| *x == g)) {
                let slot = &lp.econ.market[g];
                let sale = crate::ai::trade::sale_price_with(
                    &self.rules.balance.factors,
                    slot,
                    self.trade_skill(me) as usize,
                );
                text = text
                    .replace("<LastPlanetGoodsBuy>", &yellow(&sale.to_string()))
                    .replace(
                        "<LastPlanetGoodsSale>",
                        &yellow(&slot.buy.max(1).to_string()),
                    );
            }
        }
        if let Some(h) = self.planets.get(&k.ai.home) {
            text = text
                .replace("<HomePlanet>", &planet_name(h))
                .replace("<HomePlanetStar>", &star_name(h));
        }
        text = text
            .replace("<ShipRank>", &yellow(&self.rank_name(k.ai.rank)))
            .replace("<PlayerRank>", &yellow(&self.rank_name(me.ai.rank)))
            .replace(
                "<PlayerPirateRank>",
                &yellow(&self.pirate_rank_name(me.ai.pirate_rank)),
            );
        match f("FlyType") {
            None | Some("Any") => {}
            Some("ToItem") => {
                if k.order.kind != OrderKind::Fly || !k.ai.absolute {
                    return None;
                }
                let hook = v.hook_range(k).unwrap_or(0);
                let star = self.stars.get(&k.star)?;
                let item = star.items.iter().find(|it| {
                    let p = crate::ai::items::pickup_point((it.x, it.y), (k.x, k.y), hook);
                    let category = match it.kind {
                        0..=7 => GOODS[usize::from(it.kind)],
                        8..=41 => "Artefact",
                        42 => "Hull",
                        43..=49 => crate::ai::shop::GEAR_BLOCKS[usize::from(it.kind - 43)],
                        50..=67 => "Weapon",
                        69 => "Protoplasm",
                        _ => "",
                    };
                    (k.order.x == f64::from(p.0 as f32) || k.order.y == f64::from(p.1 as f32))
                        && match f("ShipNeedInItem") {
                            Some(need @ ("Yes" | "No")) => star
                                .ai
                                .items
                                .iter()
                                .find(|a| a.id == it.id)
                                .is_some_and(|a| {
                                    crate::ai::items::worth_for_ship(v, k, a) == (need == "Yes")
                                }),
                            _ => true,
                        }
                        && f("ItemType").is_none_or(|field| {
                            field == "Any" || (!category.is_empty() && field.contains(category))
                        })
                })?;
                if text.contains("<Item>") {
                    let fallback = GearItem {
                        id: item.id,
                        kind: item.kind,
                        owner: item.owner,
                        ..Default::default()
                    };
                    let gear = self.ai.space_gear.get(&item.id).unwrap_or(&fallback);
                    text = text.replace("<Item>", &yellow(&self.item_name(gear)));
                }
            }
            Some("ToStar") => {
                let st = (k.order.kind == OrderKind::Jump)
                    .then(|| self.stars.get(&k.order.obj))
                    .flatten()?;
                let home = self.planets.get(&k.ai.home).map(|h| h.star);
                let ok = yes_no(f("HomePlanetInToStar"), home == Some(st.id))
                    && yes_no(f("HomePlanetInCurStar"), home == Some(k.star))
                    && [
                        ("ToStarControlByKling", SIDE_DOMINATORS),
                        ("ToStarControlByPirates", SIDE_PIRATES),
                    ]
                    .into_iter()
                    // «Под кем звезда»: при любом значении, кроме `Any`, звезда с особой фракцией не годится.
                    .all(|(field, side)| {
                        f(field) == Some("Any")
                            || (!st.ai.faction
                                && yes_no_absent_no(f(field), st.ai.control[0] == side))
                    })
                    && yes_no_absent_no(f("ToStarInBattle"), st.ai.battle)
                    && self.kinds_fit(st.id, &IN_TO_STAR, d);
                if !ok {
                    return None;
                }
                text = text.replace("<ToStar>", &yellow(&st.name));
            }
            Some("ToPlanet") => {
                let p = (k.order.kind == OrderKind::Land && k.order.obj & OBJ_SHIP_BIT == 0)
                    .then(|| self.planets.get(&k.order.obj))
                    .flatten()
                    .filter(|p| matches!(p.owner, 0..=4 | 7))?;
                let faction = self.stars.get(&p.star).is_some_and(|s| s.ai.faction);
                if faction || !self.planet_cats(v, me, k, p, "ToPlanet", d) {
                    return None;
                }
                let name = if radio {
                    p.name.clone()
                } else {
                    format!("{}{}", p.name, crate::talk::planet_link(me, p))
                };
                text = text.replace("<ToPlanet>", &yellow(&name));
                if let Some(g) = f("Goods").and_then(|x| GOODS.iter().position(|y| *y == x)) {
                    let slot = &p.econ.market[g];
                    let sale = crate::ai::trade::sale_price_with(
                        &self.rules.balance.factors,
                        slot,
                        self.trade_skill(me) as usize,
                    );
                    text = text
                        .replace("<ToPlanetGoodsBuy>", &yellow(&sale.to_string()))
                        .replace("<ToPlanetGoodsSale>", &yellow(&slot.buy.max(1).to_string()));
                }
            }
            Some("ToShip") => {
                // Цель приказа — корабль; вид приказа не важен: и посадка на станцию.
                let t = ordered_ship(k).and_then(|id| self.ships.get(&id))?;
                let ok = f("ToShipType").is_none_or(|x| category_fits(x, category(t), None))
                    && listed(f("ToShipRace"), race_name(t.race))
                    && yes_no(f("ToShipInPlanet"), t.planet.is_some())
                    && yes_no(f("ToShipBad"), t.ai.enemy == k.id)
                    && listed(f("ToShipRelations"), LEVELS[level(relation(v, k, t))]);
                if !ok {
                    return None;
                }
                let linked = |text: String| {
                    if radio {
                        text
                    } else {
                        format!("{text}{}", crate::talk::ship_link(me, t))
                    }
                };
                text = text
                    .replace("<ToShip>", &yellow(&linked(t.name.clone())))
                    .replace("<ToFullShip>", &yellow(&linked(self.card_name(t))));
                if let Some(p) = t.planet.and_then(|id| self.planets.get(&id)) {
                    text = text.replace("<ToShipInPlanet>", &planet_name(p));
                }
            }
            _ => return None,
        }
        (!text.trim().is_empty()).then_some(text)
    }

    /// Функции категорий ситуационной фразы: рейтинг, доля силы, корпус, сутки до конца приказа,
    /// сравнение силы, звания, сканер, счёт кораблей вида в звезде.
    fn greeting_cats(
        &self,
        v: &View,
        me: &Ship,
        k: &Ship,
        enemy: Option<&Ship>,
        d: &BTreeMap<String, String>,
        refresh: &mut bool,
    ) -> bool {
        let f = |name: &str| d.get(name).map(|s| s.trim());
        let rated = |s: &Ship| {
            s.look.label == LABEL_RANGER && !s.ai.unrated && self.ai.ranger_ids.contains(&s.id)
        };
        // Полоса рейтинга: `remap(R − место; 0, R − 1; 0, 100)`; места — среди всех, с исключёнными.
        let rating = |s: &Ship| {
            let (place, n) = if *refresh {
                self.rating_place_all(s.id)
            } else {
                self.last_rating(s.id)
            };
            if n <= 1 {
                return 5;
            }
            cat5(
                pct((n - place) as f64, 0.0, (n - 1) as f64),
                [10, 40, 60, 90],
            )
        };
        if f("PlayerRating").is_some() && !cat_listed(f("PlayerRating"), rating(me), None) {
            return false;
        }
        if f("ShipRating").is_some() && !(rated(k) && cat_listed(f("ShipRating"), rating(k), None))
        {
            return false;
        }
        if let Some(want) = f("RatingShipWithPlayer") {
            if !rated(k) {
                return false;
            }
            *refresh = true;
            let place = self.rating_place_all(me.id).0 as f64;
            let grade = cat5(
                pct(k.ai.exp as f64, place / 3.0, 3.0 * place),
                [20, 40, 60, 80],
            );
            if !cat_listed(Some(want), grade, None) {
                return false;
            }
        }
        // Доля силы — к лучшему рейнджеру рейтинга (с игроком).
        let power = |s: &Ship| crate::ai::power::strength(v, s);
        let share = |s: &Ship| {
            let best = self
                .ai
                .ranger_ids
                .iter()
                .filter_map(|id| self.ships.get(id))
                .filter(|x| rated(x))
                .chain(std::iter::once(me))
                .map(power)
                .fold(0.0, f64::max);
            let sh = if best > 0.0 { power(s) / best } else { 1.0 };
            let p = if sh < 1.0 {
                crate::econ::remap(sh, 0.1, 1.0, 0.0, 50.0)
            } else {
                crate::econ::remap(sh, 1.0, 10.0, 50.0, 100.0)
            };
            cat5(p.round_ties_even() as i64, [20, 40, 60, 80])
        };
        if f("PlayerStrength").is_some() && !cat_listed(f("PlayerStrength"), share(me), None) {
            return false;
        }
        if f("ShipStrength").is_some() && !cat_listed(f("ShipStrength"), share(k), Some("Pirate")) {
            return false;
        }
        let hull = |s: &Ship| structure(s).map_or(5, |p| cat5(p, [20, 50, 70, 90]));
        if f("ShipStructure").is_some() && !cat_listed(f("ShipStructure"), hull(k), None) {
            return false;
        }
        if f("PlayerStructure").is_some() && !cat_listed(f("PlayerStructure"), hull(me), None) {
            return false;
        }
        if f("StrengthShipWithPlayer").is_some() {
            let pi = power(me);
            let c = cat5(pct(power(k), pi / 3.0, 3.0 * pi), [20, 40, 60, 80]);
            if !cat_listed(f("StrengthShipWithPlayer"), c, None) {
                return false;
            }
        }
        if f("ShipTurnBeforeEndOrder").is_some()
            && !num_listed(
                f("ShipTurnBeforeEndOrder"),
                self.turns_to_order_end(v, k),
                "Far",
            )
        {
            return false;
        }
        if f("PlayerTurnBeforeEndOrder").is_some()
            && !num_listed(
                f("PlayerTurnBeforeEndOrder"),
                self.turns_to_order_end(v, me),
                "Far",
            )
        {
            return false;
        }
        // У врага — только если он в той же звезде в обычном космосе, иначе условие пропускается.
        if let Some(e) = enemy.filter(|e| e.star == k.star && in_open_space(e))
            && f("ShipBadTurnBeforeEndOrder").is_some()
            && !num_listed(
                f("ShipBadTurnBeforeEndOrder"),
                self.turns_to_order_end(v, e),
                "Far",
            )
        {
            return false;
        }
        let rank = |s: &Ship| crate::rank::RANK_KEYS[usize::from(s.ai.rank.min(7))];
        if !listed(f("PlayerRank"), rank(me)) || !listed(f("ShipRank"), rank(k)) {
            return false;
        }
        let pirate =
            |s: &Ship| crate::talk::cb::PIRATE_RANK_KEYS[usize::from(s.ai.pirate_rank.min(7))];
        if !listed(f("PlayerPirateRank"), pirate(me)) {
            return false;
        }
        if f("RankShipWithPlayer").is_some() {
            if !ordinary(k) {
                return false;
            }
            for (ship, player) in [
                (k.ai.rank, me.ai.rank),
                (k.ai.pirate_rank, me.ai.pirate_rank),
            ] {
                let c = (i32::from(ship) - i32::from(player) + 3).clamp(1, 5);
                if !cat_listed(f("RankShipWithPlayer"), c as usize, None) {
                    return false;
                }
            }
        }
        let scans = self.radar_dist(k) > 0.0 && self.scan_pierces(k, me);
        if !yes_no(f("ShipMayScanPlayer"), scans) {
            return false;
        }
        // Товарные классы — только при поле `Goods`.
        let goods = f("Goods").and_then(|g| GOODS.iter().position(|x| *x == g));
        let bounds = self.price_bounds();
        if let Some(g) = goods {
            let cnt = |s: &Ship| count_class(i64::from(s.ai.cargo[g].count), bounds[g].stock);
            if !cat_listed(f("ShipGoodsCnt"), cnt(k), None)
                || !cat_listed(f("PlayerGoodsCnt"), cnt(me), None)
            {
                return false;
            }
        }
        // Последняя планета посадки `К`: должна быть, раса или пираты, звезда без особой фракции. Вся группа полей — только
        // при заданном `LastPlanetRace`.
        if f("LastPlanetRace").is_some() {
            let Some(lp) = self.greeting_last_planet(k) else {
                return false;
            };
            if let Some(want) = f("LastPlanetDistToShipInTurn") {
                // В другой звезде нет местного пути (-1), стоячий не долетит никогда — фраза не годится. Сутки в
                // своей считаем так же, как для приказа посадки.
                if lp.star != k.star || self.day_speed(k) <= 0.0 {
                    return false;
                }
                let (x, y) = v.planet_pos(lp);
                let turns = self.greeting_turns(k, (x - k.x).hypot(y - k.y));
                if !num_listed(Some(want), turns, "Far") {
                    return false;
                }
            }
            if !self.planet_cats(v, me, k, lp, "LastPlanet", d) {
                return false;
            }
        }
        self.kinds_fit(k.star, &IN_CUR_STAR, d)
    }

    /// Счёт кораблей по видам в звезде `star`: до 10, `Many` = 10.
    fn kinds_fit(&self, star: StarId, kinds: &[(&str, u8)], d: &BTreeMap<String, String>) -> bool {
        kinds.iter().all(|&(field, label)| {
            let Some(want) = d.get(field).map(|x| x.trim()) else {
                return true;
            };
            let n = self
                .ships
                .values()
                .filter(|x| {
                    x.star == star
                        && x.ship_type == i32::from(label)
                        && x.ai.type_key.is_empty()
                        && !(self.script_bound(x) && self.script_text_set(x.id))
                })
                .take(10)
                .count();
            num_listed(Some(want), n, "Many")
        })
    }

    /// Поля планеты `p` с приставкой `pre`: `LastPlanet…` — последняя планета посадки `К`, `ToPlanet…` —
    /// планета приказа `К`. Раса, отношение к `И`, родная ли, расы, экономика, правление, в этой ли звезде, та ли это
    /// последняя планета, и товарные классы при поле `Goods`.
    fn planet_cats(
        &self,
        v: &View,
        me: &Ship,
        k: &Ship,
        p: &Planet,
        pre: &str,
        d: &BTreeMap<String, String>,
    ) -> bool {
        let field = |name: &str| d.get(&format!("{pre}{name}")).map(|x| x.trim());
        let race = race_name(p.race);
        let rel = LEVELS[level(crate::ai::ranger::planet_relation(v, p, me))];
        let econ = ECONOMY
            .get(usize::from(p.econ.economy))
            .copied()
            .unwrap_or("-");
        let gov = GOVERNMENT
            .get(usize::from(p.econ.government))
            .copied()
            .unwrap_or("-");
        let last = self.greeting_last_planet(k);
        let ok = listed(field("Race"), race)
            && listed(field("Relations"), rel)
            && yes_no(field("IsHomePlanet"), p.id == k.ai.home)
            && yes_no(field("RaceIsShipRace"), p.race == k.race)
            && yes_no(field("RaceIsPlayerRace"), p.race == me.race)
            && listed(field("Economy"), econ)
            && listed(field("Goverment"), gov)
            && yes_no(field("InCurStar"), p.star == k.star)
            && (pre != "ToPlanet"
                || yes_no_absent_no(field("IsLastPlanet"), last.is_some_and(|l| l.id == p.id)))
            && yes_no(
                field("RaceIsLastPlanetRace"),
                last.is_some_and(|l| l.race == p.race),
            );
        if !ok {
            return false;
        }
        let Some(g) = d
            .get("Goods")
            .and_then(|x| GOODS.iter().position(|y| *y == x.trim()))
        else {
            return true;
        };
        let bounds = self.price_bounds();
        let slot = &p.econ.market[g];
        let buy = i64::from(slot.buy.max(1));
        let sale = crate::ai::trade::sale_price_with(
            &self.rules.balance.factors,
            slot,
            self.trade_skill(me) as usize,
        );
        // Имена даны от лица планеты: Sale — игрок купит, Buy — продаст.
        cat_listed(field("GoodsSale"), price_class(buy, &bounds[g]), None)
            && cat_listed(field("GoodsBuy"), price_class(sale, &bounds[g]), None)
            && cat_listed(
                field("GoodsCnt"),
                count_class(i64::from(slot.count), bounds[g].stock),
                None,
            )
    }

    /// Обычный корабль, в который целит игрок `me` (враг, приказ, орудие) и который сам в него не целит: собеседник `k`
    /// к нему «отлично», а он к игроку — «война».
    fn attacked_friend(&self, v: &View, me: &Ship, k: &Ship) -> Option<&Ship> {
        let aims = |a: &Ship, b: &Ship| {
            a.ai.enemy == b.id
                || ordered_ship(a) == Some(b.id)
                || (a.gear.equipment.iter())
                    .any(|i| i.installed && i.target == (crate::targets::TARGET_SHIP, b.id))
        };
        v.ships_in(k.star)
            .iter()
            .filter_map(|id| self.ships.get(id))
            .filter(|x| x.id != me.id && x.id != k.id && ordinary(x) && in_open_space(x))
            .find(|x| {
                aims(me, x)
                    && !aims(x, me)
                    && level(relation(v, k, x)) == 4
                    && level(relation(v, x, me)) == 0
            })
    }

    /// Последняя планета посадки корабля для приветствия: есть, раса (0…4) или пираты, звезда без особой
    /// фракции.
    fn greeting_last_planet(&self, k: &Ship) -> Option<&Planet> {
        self.planets
            .get(&k.ai.last_planet)
            .filter(|p| matches!(p.owner, 0..=4 | 7))
            .filter(|p| self.stars.get(&p.star).is_none_or(|s| !s.ai.faction))
    }

    /// Сутки до конца приказа: `min(10, Round(расстояние / (скорость + 1)) + 1)`; расстояние — до точки приказа
    /// («лететь», прыжок, дыра), до планеты или корабля посадки, до цели «следовать»; прочие приказы — 0.
    fn turns_to_order_end(&self, v: &View, s: &Ship) -> usize {
        let o = s.order;
        let to = |p: (f64, f64)| (s.x - p.0).hypot(s.y - p.1);
        let d = match o.kind {
            OrderKind::Fly | OrderKind::Jump | OrderKind::Hole => to((o.x, o.y)),
            OrderKind::Land if o.obj & OBJ_SHIP_BIT != 0 => self
                .ships
                .get(&(o.obj & !OBJ_SHIP_BIT))
                .map_or(0.0, |t| to((t.x, t.y))),
            OrderKind::Land => self
                .planets
                .get(&o.obj)
                .map_or(0.0, |p| to(v.planet_pos(p))),
            OrderKind::Follow => self.ships.get(&o.obj).map_or(0.0, |t| to((t.x, t.y))),
            _ => 0.0,
        };
        self.greeting_turns(s, d)
    }

    fn greeting_turns(&self, s: &Ship, d: f64) -> usize {
        let speed = self.day_speed(s);
        ((d / (speed + 1.0)).round_ties_even() as usize + 1).min(10)
    }

    // ---------------------------------------------------------------- меню

    /// Корабли звезды игрока в его радаре (не станции, в обычном космосе), кроме него самого и собеседника.
    pub(crate) fn radar_ships(&self, me: &Ship, k: &Ship) -> Vec<ShipId> {
        let v = View::new(self);
        let range = v.radar_range(me);
        v.ships_in(me.star)
            .iter()
            .filter_map(|id| self.ships.get(id))
            .filter(|x| x.id != me.id && x.id != k.id && !x.is_station() && in_open_space(x))
            .filter(|x| (me.x - x.x).hypot(me.y - x.y) <= range)
            .map(|x| x.id)
            .collect()
    }

    /// Цели пунктов «атакуй <цель>»: враждебен игроку и целит в него (не доминатор), или игрок целит в него.
    pub(crate) fn attack_targets(&self, me: &Ship, k: &Ship) -> Vec<ShipId> {
        self.attack_options(me, k).1
    }

    fn attack_options(&self, me: &Ship, k: &Ship) -> (bool, Vec<ShipId>) {
        let v = View::new(self);
        let range = v.radar_range(me);
        let mut shared = false;
        let mut targets = Vec::new();
        for id in v.ships_in(me.star) {
            let Some(x) = self.ships.get(id) else {
                continue;
            };
            if matches!(x.ai.target_limit, 1 | 2) {
                continue;
            }
            let pending = self.follow_targets.get(&me.id) == Some(id);
            let ordered = ordered_ship(me) == Some(*id);
            if ordered_ship(k) == Some(*id)
                && (pending || ordered)
                && level(relation(&v, k, x)) == 0
                && level(relation(&v, me, x)) == 0
            {
                shared = true;
                continue;
            }
            if *id == me.id
                || *id == k.id
                || !in_open_space(x)
                || (me.x - x.x).hypot(me.y - x.y) >= range
            {
                continue;
            }
            let aimed = me
                .gear
                .equipment
                .iter()
                .any(|it| it.installed && it.target == (crate::targets::TARGET_SHIP, *id));
            if pending
                || aimed
                || ((ordered
                    || (ordered_ship(x) == Some(me.id) && x.look.label != LABEL_DOMINATOR))
                    && level(relation(&v, x, me)) == 0)
            {
                targets.push(*id);
            }
        }
        (shared || !targets.is_empty(), targets)
    }

    /// Рейнджер-NPC с обликом ветерана: человек, не женщина, номер кратен 6, родился до 666-го
    /// дня.
    pub fn veteran_look(&self, k: &Ship) -> bool {
        k.look.label == LABEL_RANGER
            && k.race == 2
            && k.id
                .is_multiple_of(self.rules.balance.bargaining.old_hull_div)
            && k.ai.birth_day < self.rules.balance.bargaining.old_hull_day
            && !(k.human || k.player.is_some())
            && !female(k)
    }

    fn old_hull_ok(&self, v: &View, me: &Ship, k: &Ship) -> bool {
        self.veteran_look(k)
            && !me.look.chameleon
            && relation(v, k, me) >= self.rules.balance.bargaining.old_hull_relation
    }

    /// Шаг `n` разговора о старом корпусе: реплика рейнджера и следующий ответ игрока; у напарника — ключи `…P`
    /// (начало, `_1`, `_1_4`); последний шаг — «выход».
    fn old_hull(&self, me: ShipId, k: ShipId, n: u8) -> ShipTalk {
        let p = self.ships.get(&k).is_some_and(|s| s.ai.partner == me);
        let pp = |a: &'static str, b: &'static str| if p { a } else { b };
        let (say, next): (&str, Vec<(&str, ShipAct)>) = match n {
            0 if p => (
                "RangerAnswerP",
                vec![("PlayerSend_1P", ShipAct::OldHull(1))],
            ),
            0 => (
                "RangerAnswer",
                vec![
                    ("PlayerSend_1", ShipAct::OldHull(1)),
                    ("PlayerSend_2", ShipAct::OldHullNo),
                ],
            ),
            1 => (
                pp("RangerAnswer_1P", "RangerAnswer_1"),
                vec![("PlayerSend_1_1", ShipAct::OldHull(2))],
            ),
            2 => (
                "RangerAnswer_1_1",
                vec![("PlayerSend_1_2", ShipAct::OldHull(3))],
            ),
            3 => (
                "RangerAnswer_1_2",
                vec![("PlayerSend_1_3", ShipAct::OldHull(4))],
            ),
            4 => (
                "RangerAnswer_1_3",
                vec![(pp("PlayerSend_1_4P", "PlayerSend_1_4"), ShipAct::OldHull(5))],
            ),
            _ => (pp("RangerAnswer_1_4P", "RangerAnswer_1_4"), Vec::new()),
        };
        self.old_hull_say(me, k, say, next)
    }

    fn old_hull_say(
        &self,
        me: ShipId,
        k: ShipId,
        say: &str,
        next: Vec<(&str, ShipAct)>,
    ) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let pre = "Talk.ExTalk.OldHull";
        let mut answers: Vec<ShipLine> = next
            .into_iter()
            .map(|(key, act)| ShipLine {
                text: self.player_says(i, s, &format!("{pre}{key}")),
                act,
            })
            .collect();
        if answers.is_empty() {
            answers.push(ShipLine {
                text: self.player_says(i, s, "Talk.Exit"),
                act: ShipAct::Exit,
            });
        }
        ShipTalk {
            ship: k,
            text: self.ship_says(i, s, &format!("{pre}{say}")),
            answers,
            ..ShipTalk::default()
        }
    }

    /// Текст корабля и встроенное меню.
    pub(crate) fn talk_menu(&self, me: ShipId, k: ShipId, text: String) -> ShipTalk {
        let (Some(i), Some(s)) = (self.ships.get(&me), self.ships.get(&k)) else {
            return ShipTalk {
                ship: k,
                text,
                ..ShipTalk::default()
            };
        };
        let mut answers = self.menu_lines(i, s);
        answers.push(ShipLine {
            text: self.player_says(i, s, "Talk.Exit"),
            act: ShipAct::Exit,
        });
        ShipTalk {
            ship: k,
            text,
            answers,
            money: 0,
            scripted: false,
            trade: false,
            planet: None,
            peer: false,
        }
    }

    /// Пункты меню без «выхода».
    fn menu_lines(&self, me: &Ship, k: &Ship) -> Vec<ShipLine> {
        if k.look.label == LABEL_DOMINATOR {
            return self.dom_lines(me, k);
        }
        if k.look.label == crate::drone::LABEL_TRANCLUCATOR {
            return self.drone_lines(me, k);
        }
        let mut out = Vec::new();
        // Узнать игрока должен именно этот собеседник. У скрипта,
        // пиратов и напарников ответ может отличаться при той же маскировке.
        // Пункты скриптов добавляются отдельно, выход остаётся в talk_menu.
        if !ordinary(k) {
            return out;
        }
        let known = !crate::cloak::on_ordinary(self, me, k);
        let v = View::new(self);
        let hostile = level(relation(&v, k, me)) == 0;
        let partner = k.ai.partner == me.id;
        let partner_pirate = partner && k.look.label == LABEL_PIRATE;
        let common = known && !partner_pirate;
        let together = common && (!hostile || partner);
        let (has_attack, targets) = if together {
            self.attack_options(me, k)
        } else {
            (false, vec![])
        };
        let line = |key: &str, act: ShipAct| ShipLine {
            text: self.player_says(me, k, key),
            act,
        };
        if common && !partner {
            if hostile {
                out.push(line("Talk.Truce.PlayerSend", ShipAct::Truce));
            }
            if !has_attack {
                let sick = me.gear.full_effect(5);
                let or_gray = |a: ShipAct| if sick { ShipAct::Blocked } else { a };
                out.push(line("Talk.Money.PlayerSend", or_gray(ShipAct::Pay)));
                out.push(line("Talk.Goods.PlayerSend", or_gray(ShipAct::Goods)));
            }
        }
        for t in targets {
            let x = &self.ships[&t];
            // Полное имя цели, значок — после всей строки, за знаками препинания.
            let text = self
                .player_says(me, k, "Talk.Attack.PlayerSend")
                .replace("<Target>", &self.card_name(x));
            out.push(ShipLine {
                text: text + &crate::talk::ship_link(me, x),
                act: ShipAct::Attack(t),
            });
        }
        if together {
            out.push(line("Talk.Attack.PlayerOffersAttack", ShipAct::Together));
        }
        if known || k.look.label == LABEL_PIRATE {
            self.deal_lines(me, k, &mut out);
        }
        if !known {
            return out;
        }
        out.extend(self.support_line(me, k));
        // Разговор о старом корпусе — после торговли; напарнику — `…P`.
        if self.old_hull_ok(&v, me, k) {
            let key = if partner {
                "Talk.ExTalk.OldHullPlayerSendP"
            } else {
                "Talk.ExTalk.OldHullPlayerSend"
            };
            out.push(line(key, ShipAct::OldHull(0)));
        }
        out
    }

    // ---------------------------------------------------------------- ответы

    fn ship_talk_answer(&mut self, player: PlayerId, me: ShipId, id: u32) -> Result<(), Reject> {
        if let Some(p) = self.players.get_mut(&player) {
            p.talk_sound = None;
            p.talk_repair = None;
        }
        let talk = self
            .players
            .get(&player)
            .and_then(|p| p.ship_talk.clone())
            .ok_or(Reject::NoTalk)?;
        let line = talk
            .answers
            .get(id as usize)
            .cloned()
            .ok_or(Reject::NoAnswer)?;
        let k = talk.ship;
        if talk.planet.is_none() && !self.ships.contains_key(&k) {
            self.ship_talk_end(player);
            return Ok(());
        }
        self.script_flow.leave_talk = false;
        self.view_restore(me);
        // Разговор скрипта ведёт тот, чьё окно: и `Player()` в коде его ответов — он.
        let speaker = self.script_speaker;
        let script = match &line.act {
            ShipAct::Script { script, .. } => Some(*script),
            ShipAct::Inject(i) => Some(i.script),
            _ => None,
        };
        if script.is_some() {
            self.script_speaker = Some(me);
        }
        // Меню после строки мода или своего скрипта у гостя — снова только с такими строками ([`World::as_speaker`]).
        self.script_flow.mods_only =
            script.is_some_and(|i| self.script_from_mod(i) || self.script_owner(i) != 0);
        self.script_flow.ruled = false;
        let next = match line.act {
            ShipAct::Blocked | ShipAct::BlockedExit => return Ok(()),
            act if talk.peer && !matches!(act, ShipAct::Exit | ShipAct::ExchangeNo) => {
                self.peer_answer(player, me, k, &act)
            }
            ShipAct::Exit | ShipAct::ExchangeNo => {
                self.ship_talk_end(player);
                return Ok(());
            }
            ShipAct::Cancel => Some(self.greet_menu(me, k)),
            ShipAct::Inject(i) => {
                self.with_talk_code(TalkCode::Space, |w| w.ship_inject(me, k, &i, &talk))
            }
            ShipAct::Hail(n) => return self.hail_talk_answer(player, n),
            ShipAct::Drone(n) => self.drone_answer(me, k, n),
            // Свой дрон всегда согласен атаковать.
            ShipAct::Attack(t) | ShipAct::TogetherOn(t) if self.is_my_drone(me, k) => {
                Some(self.drone_attack(me, k, t))
            }
            ShipAct::Truce => Some(self.truce_open(me, k)),
            ShipAct::TruceSum => Some(self.truce_sum(me, k, talk.money)),
            ShipAct::TruceLess => Some(
                self.truce_show(
                    me,
                    k,
                    (talk.money / self.rules.balance.bargaining.bargain)
                        .max(self.rules.balance.bargaining.truce_min),
                ),
            ),
            ShipAct::TruceMore => {
                let cap = self.ships[&me].ai.money;
                Some(
                    self.truce_show(
                        me,
                        k,
                        talk.money
                            .saturating_mul(self.rules.balance.bargaining.bargain)
                            .min(cap),
                    ),
                )
            }
            ShipAct::Pay => Some(self.pay_open(me, k)),
            ShipAct::PaySum => Some(self.pay_sum(me, k, talk.money)),
            ShipAct::PayLess => {
                Some(self.pay_show(me, k, talk.money / self.rules.balance.bargaining.bargain))
            }
            ShipAct::PayMore => Some(
                self.pay_show(
                    me,
                    k,
                    talk.money
                        .saturating_mul(self.rules.balance.bargaining.bargain),
                ),
            ),
            ShipAct::Goods => Some(self.goods_open(me, k)),
            ShipAct::Attack(t) => Some(self.ask_attack(me, k, t)),
            ShipAct::Together => Some(self.together(me, k)),
            ShipAct::TogetherOn(t) => Some(self.ask_attack(me, k, t)),
            ShipAct::Script {
                script,
                answer,
                special,
            } => self.ship_script_answer(me, k, script, answer, special, &talk),
            ShipAct::Support(sup) => self.support_answer(me, k, &sup),
            ShipAct::DomSay(n) => Some(self.dom_say(me, k, n)),
            ShipAct::DomProgram(n) => Some(self.dom_program_run(me, k, n)),
            ShipAct::OldHull(n) => Some(self.old_hull(me, k, n)),
            ShipAct::OldHullNo => {
                // Отказ: отношение рейнджера к игроку −15.
                self.bump_relation(k, me, -15);
                Some(self.old_hull_say(me, k, "RangerAnswer_2", Vec::new()))
            }
            other => self.deal_answer(me, k, &other, &talk),
        };
        self.script_flow.mods_only = false;
        self.script_speaker = speaker;
        match next {
            Some(mut t) => {
                // Встроенное подменю — тоже под правилами `AddDialogBlock`.
                if !self.script_flow.ruled && !talk.peer {
                    self.block_ship_lines(me, k, &mut t.answers);
                }
                t.planet = talk.planet;
                self.set_ship_talk(player, t);
            }
            None => self.ship_talk_end(player),
        }
        Ok(())
    }

    /// Возврат в меню с ответом корабля `text`: третий блок скриптов «с сохранением текста» —
    /// строки вставок есть, замена приветствия вытесняет ответ.
    pub(crate) fn answer_menu(&mut self, me: ShipId, k: ShipId, text: String) -> ShipTalk {
        self.ship_menu3(me, k, text, true)
    }

    /// То же с текстом корабля по ключу.
    pub(crate) fn say_menu(&mut self, me: ShipId, k: ShipId, key: &str) -> ShipTalk {
        let text = self.ship_says(&self.ships[&me], &self.ships[&k], key);
        self.answer_menu(me, k, text)
    }

    fn refuse_menu(&mut self, me: ShipId, k: ShipId, key: &str) -> ShipTalk {
        let text = self.ship_says(&self.ships[&me], &self.ships[&k], key);
        ShipTalk {
            text: text.clone(),
            ..self.answer_menu(me, k, text)
        }
    }

    /// Возврат к приветствию (там же): приветствие заново, третий блок — как при входе, со всеми текстами вставок.
    pub(crate) fn greet_menu(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        let text = self.ship_greeting(me, k);
        self.ship_menu3(me, k, text, false)
    }

    /// Текст корабля по ключу и одна строка «выход».
    pub(crate) fn say_exit(&self, me: ShipId, k: ShipId, text: String) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        ShipTalk {
            ship: k,
            text,
            answers: vec![ShipLine {
                text: self.player_says(i, s, "Talk.Exit"),
                act: ShipAct::Exit,
            }],
            money: 0,
            scripted: false,
            trade: false,
            planet: None,
            peer: false,
        }
    }

    /// У игрока перемирие с кораблём.
    fn truced(&self, me: ShipId, k: ShipId) -> bool {
        self.ships.get(&me).is_some_and(|s| s.ai.truce == k)
    }

    /// Игрок вытряс из корабля деньги или груз меньше 30 суток назад (там же, 3).
    fn extorted_lately(&self, me: ShipId, k: ShipId) -> bool {
        // При импорте .sav есть только дата у корабля. Для совместной
        // партии с уже известным получателем храним договор по паре.
        (!self.talk_pacts.iter().any(|p| p.ship == k)
            && self
                .ships
                .get(&k)
                .is_some_and(|s| !crate::hail::tribute_ready(self, s)))
            || self.talk_pacts.iter().any(|p| {
                p.ship == k
                    && p.player == me
                    && self.day.saturating_sub(p.day) < self.rules.balance.bargaining.pact_days
            })
    }

    /// «Уже договорились» в самом ответе корабля — все три условия: ещё и флаг «договор» (корабль отдавал игроку
    /// груз). Вход в торг и его показ смотрят меньше: «мир» — перемирие, «плати» — перемирие или 30 суток.
    fn pact(&self, me: ShipId, k: ShipId) -> bool {
        self.truced(me, k)
            || (self.ships.get(&k)).is_some_and(|s| me != 0 && s.ai.cargo_pact == me)
            || self.extorted_lately(me, k)
    }

    /// «День вымогательства игрока» у корабля := сегодня.
    fn add_pact(&mut self, me: ShipId, k: ShipId) {
        let day = self.day;
        if let Some(ship) = self.ships.get_mut(&k) {
            ship.ai.tribute_day = i32::try_from(day).unwrap_or(i32::MAX);
        }
        self.talk_pacts.retain(|p| {
            !(p.ship == k && p.player == me)
                && day.saturating_sub(p.day) < self.rules.balance.bargaining.pact_days
        });
        self.talk_pacts.push(TalkPact {
            ship: k,
            player: me,
            day,
        });
    }

    /// Прибавка обаяния рейнджера `to` к улучшению отношения `delta`.
    pub(crate) fn charm_gain(&self, to: &Ship, delta: i32) -> i32 {
        let charm = crate::ai::buy::skill_of(self, to, 4).max(0);
        let share = self.rules.balance.bargaining.charm;
        crate::speed::round_even(f64::from(charm) * f64::from(delta) * share) as i32
    }

    pub(crate) fn bump_relation(&mut self, a: ShipId, to: ShipId, mut delta: i32) {
        let Some(i) = self.ai.ranger_ids.iter().position(|id| *id == to) else {
            return;
        };
        let Some(s) = self.ships.get(&a) else {
            return;
        };
        if s.owner == OWNER_DOMINATORS || s.look.label == LABEL_DOMINATOR {
            return;
        }
        let now = if s.look.label == LABEL_MILITARY {
            let home = s.ai.home;
            self.player_relation_add(home, to, delta);
            self.planets
                .get(&home)
                .and_then(|p| p.ai.relations.get(i))
                .map(|r| i32::from(*r))
        } else {
            if delta > 0
                && let Some(t) = self.ships.get(&to)
            {
                delta += self.charm_gain(t, delta);
            }
            self.ships
                .get_mut(&a)
                .and_then(|s| s.ai.relations.get_mut(i))
                .map(|r| {
                    *r = (i32::from(*r) + delta).clamp(0, 100) as u8;
                    i32::from(*r)
                })
        };
        let mate = self
            .ships
            .get(&a)
            .is_some_and(|s| s.look.label == LABEL_RANGER && s.ai.partner == to);
        let now = if mate && now.is_some_and(|r| r <= self.rules.balance.bargaining.partner_check) {
            self.partner_leave_check(a);
            self.ships
                .get(&a)
                .and_then(|s| s.ai.relations.get(i))
                .map(|r| i32::from(*r))
        } else {
            now
        };
        if now.is_some_and(|r| r < self.rules.balance.bargaining.hostility) {
            let (star, e) = (self.ships[&a].star, self.ships[&a].ai.enemy);
            if (e == 0 || self.ships.get(&e).is_none_or(|x| x.star != star))
                && let Some(s) = self.ships.get_mut(&a)
            {
                s.ai.enemy = to;
            }
        }
    }

    /// Отношение планеты `p` к рейнджеру `to` += `delta` — правило планеты ([`World::player_relation_add`]).
    fn bump_planet(&mut self, p: PlanetId, to: ShipId, delta: i32) {
        self.player_relation_add(p, to, delta);
    }

    /// Перемирие, которое заключает `y` с `x`: у обоих снимаются враг друг на друга, цели орудий и следование
    /// друг за другом; поле «перемирие» := `x` только у `y` (у игрока-`x` ещё := `y`); `y` — рейнджер и отношение `x` к
    /// нему < 10 — оно +10; `x` — рейнджер — отношение `y` к нему +30.
    /// Затем по списку звезды (п. 8): чей напарник или хозяин — `y`, заключает такое же **полное** перемирие с `x`, чей —
    /// `x`, — с `y`; согласившийся в нём — напарник или дрон. Поэтому «перемирие» игрока указывает на последнего из них.
    pub(crate) fn make_truce(&mut self, y: ShipId, x: ShipId) {
        self.truce_tree(y, x, &mut Vec::new());
    }

    /// `path` — пары, чьи перемирия сейчас заключаются: кольцо «напарник напарника» обход не зацикливает.
    fn truce_tree(&mut self, y: ShipId, x: ShipId, path: &mut Vec<(ShipId, ShipId)>) {
        if path.contains(&(y, x)) {
            return;
        }
        path.push((y, x));
        self.truce_pair(y, x);
        let star = self.ships.get(&y).map_or(0, |s| s.star);
        let list = View::new(self).ships_in(star).to_vec();
        for id in list.into_iter().filter(|id| *id != y && *id != x) {
            let leader = self.ships.get(&id).map_or(0, |s| {
                s.ai.drone.as_ref().map_or(s.ai.partner, |d| d.master)
            });
            if leader != 0 && leader == y {
                self.truce_tree(id, x, path);
            } else if leader != 0 && leader == x {
                self.truce_tree(id, y, path);
            }
        }
        path.pop();
    }

    pub(crate) fn truce_pair(&mut self, y: ShipId, x: ShipId) {
        let (Some(ys), Some(xs)) = (self.ships.get(&y), self.ships.get(&x)) else {
            return;
        };
        let star = (ys.star == xs.star).then_some(ys.star);
        // Не терять перемирие, заключённое ещё до входа второго игрока.
        let party = ys.player.is_none() && self.players.len() > 1;
        let former =
            (party && self.players.values().any(|p| p.ship == ys.ai.truce)).then_some(ys.ai.truce);
        let next = (party && xs.player.is_some()).then_some(x);
        for (a, b) in [(y, x), (x, y)] {
            let mut followed = false;
            if let Some(s) = self.ships.get_mut(&a) {
                if s.ai.enemy == b {
                    s.ai.enemy = 0;
                }
                // П. 4: и перехватчики друг на друга снимаются.
                if s.ai.swarm.1 == b {
                    crate::flagship::set_swarm(s, 0, 0);
                }
                for it in &mut s.gear.equipment {
                    if it.target == (crate::targets::TARGET_SHIP, b) {
                        it.target = (0, 0);
                    }
                }
                // П. 7: боевые состояния друг от друга — без источника, «давление набегов» снято.
                for e in s.ai.effects.iter_mut().filter(|e| e.source == b) {
                    e.source = 0;
                }
                s.ai.pressure = 0.0;
                if stop_following(s, b) {
                    // Показатели и скорость считаются заново только у следовавшего.
                    recalc_speed(s);
                    followed = true;
                    // П. 6: следовавший (не игрок) — сутки заново.
                    if s.player.is_none() && !s.human && !self.ai.rerun.contains(&a) {
                        self.ai.rerun.push(a);
                    }
                }
            }
            if followed {
                self.refresh_ship_measures(a);
            }
            if self.follow_targets.get(&a) == Some(&b) {
                self.follow_targets.remove(&a);
            }
        }
        if let Some(s) = self.ships.get_mut(&y) {
            for player in former.into_iter().chain(next) {
                if !s.ai.player_truces.contains(&player) {
                    s.ai.player_truces.push(player);
                }
            }
            s.ai.truce = x;
        }
        self.end_hunt(Some(y), x);
        // У NPC-`x` поле не меняется, у игрока — := `y` (п. 3).
        if let Some(s) = self.ships.get_mut(&x)
            && s.player.is_some()
        {
            s.ai.truce = y;
        }
        // П. 9: выпущенные друг по другу ракеты теряют цель.
        let ship = crate::targets::TARGET_SHIP;
        for m in star
            .and_then(|z| self.stars.get_mut(&z))
            .into_iter()
            .flat_map(|z| &mut z.missiles)
        {
            if [(y, (ship, x)), (x, (ship, y))].contains(&(m.owner, m.target)) {
                m.target = (0, 0);
            }
        }
        self.truce_relations(y, x);
    }

    /// Отношения после перемирия, которое заключил `y` с `x`: `y` — рейнджер и отношение `x` к нему
    /// ниже 10 — оно +10; `x` — рейнджер — отношение `y` к нему +30.
    pub(crate) fn truce_relations(&mut self, y: ShipId, x: ShipId) {
        let (Some(ys), Some(xs)) = (self.ships.get(&y), self.ships.get(&x)) else {
            return;
        };
        let (y_ranger, x_ranger) = (ys.ship_type == 1, xs.ship_type == 1);
        let cfg = &self.rules.balance.bargaining;
        let low = y_ranger && relation(&View::new(self), xs, ys) < cfg.hostility;
        let (gain, back) = (cfg.truce_gain, cfg.truce_return);
        if low {
            self.bump_relation(x, y, gain);
        }
        if x_ranger {
            self.bump_relation(y, x, back);
        }
    }

    pub(crate) fn truce_refusal(&self, me: &Ship, k: &Ship) -> Option<&'static str> {
        use crate::ai::relation::{
            ST_ACTIVE_COALITION, ST_ACTIVE_PIRATE, ST_MIL_COALITION, ST_MIL_PIRATE,
        };
        let star = self.stars.get(&me.star);
        let faction = star.is_some_and(|s| s.ai.faction);
        match k.look.label {
            LABEL_PIRATE if k.look.pirate_kind != 0 => {
                let coalition_side =
                    matches!(me.ai.standing, ST_MIL_COALITION | ST_ACTIVE_COALITION);
                let main = self
                    .planets
                    .values()
                    .find(|p| p.ai.main_pirate && p.owner == OWNER_PIRATES);
                let pirate_star = star.is_some_and(|s| s.ai.control[0] == SIDE_PIRATES);
                let away = !pirate_star || faction || main.is_none_or(|p| p.star == me.star);
                (coalition_side && away).then_some("Talk.Refuse.Pirate")
            }
            LABEL_MILITARY => {
                let pirate_side = matches!(me.ai.standing, ST_ACTIVE_PIRATE | ST_MIL_PIRATE);
                let coalition_star =
                    star.is_some_and(|s| s.ai.control[0] == SIDE_COALITION) && !faction;
                (me.ai.standing == ST_MIL_PIRATE || (!coalition_star && pirate_side))
                    .then_some("Talk.Refuse.Warrior")
            }
            _ => None,
        }
    }

    /// Правило ответа на «мир» с суммой `m`: рейнджер, транспорт, пират — страх, малый шанс или сумма больше
    /// `remap(Шанс %; 0 → ДБ(1), 100 → ДБ(3 / 4 / 5))`; у пирата условия про шанс — только если он принимает выкуп от
    /// `me`; военный — `m > богатство / 15`, даром никогда. Правило клана: пират владельца 7 любого подвида, `me` —
    /// обычный корабль не владельца 7, звезда `me` пиратская без своей фракции и у `me` есть победы над пиратами здесь
    /// (`system_wins[1]`) — только `m > 2·богатство/15`; военный: `me` — обычный корабль владельца 7, звезда
    /// коалиционная, у `me` есть победы над «обычными» здесь (`system_wins[2]`) — `m > 2·богатство/15`.
    pub(crate) fn truce_agrees(&self, me: ShipId, k: ShipId, m: u32) -> bool {
        World::truce_answer(&View::new(self), &self.ships[&me], &self.ships[&k], m).0
    }

    /// Ответ `k` на «мир» с суммой `m` в разговоре: пересчёт страха остаётся у корабля и при отказе; `None` —
    /// «уже договорились», страх не пересчитывается.
    fn truce_reply(&mut self, me: ShipId, k: ShipId, m: u32) -> Option<bool> {
        if self.pact(me, k) {
            return None;
        }
        let (yes, recount) =
            World::truce_answer(&View::new(self), &self.ships[&me], &self.ships[&k], m);
        if let (Some(r), Some(s)) = (recount, self.ships.get_mut(&k)) {
            r.apply(s);
        }
        Some(yes)
    }

    /// Страх собеседника `k` пересчитан в разговоре: новый враг, давление
    /// набега и сам признак остаются у него.
    fn recount_fear(&mut self, k: ShipId) -> bool {
        let r = fear::recount(&View::new(self), &self.ships[&k]);
        if let Some(s) = self.ships.get_mut(&k) {
            r.apply(s);
        }
        r.fear
    }

    /// То же правило в виде `v` (решения дня видят корабли, решившие раньше): согласие `s` на «мир» с `i` и пересчёт
    /// страха, если до него дошло, — у рейнджера, транспорта и пирата, кроме ветки клана: он меняет врага и давление набега `s` при любом ответе.
    pub(crate) fn truce_answer(
        v: &View,
        i: &Ship,
        s: &Ship,
        m: u32,
    ) -> (bool, Option<fear::Recount>) {
        let this = v.w;
        let star = this.stars.get(&i.star);
        let side = star.map(|x| x.ai.control[0]);
        let faction = star.is_some_and(|x| x.ai.faction);
        let i_pirate = i.owner == OWNER_PIRATES;
        // `И` — обычный корабль.
        let i_usual = matches!(i.look.label, 1..=4 | 255) || this.is_player_ship(i);
        let bargain = &this.rules.balance.bargaining;
        let wealth = current_wealth(s);
        let share = |n| this.talk_wealth_share(s, n);
        let ch = chance(v, s, i);
        let pct = chance_percent_with(&this.rules.balance.strength, ch);
        let hull = hull_percent(v, s);
        let m = f64::from(m);
        let weak = |limit: f64| (ch < 1.0 && hull < bargain.weak_hull) || ch < limit;
        // Страх — первая проверка; «принимает выкуп» и дальнейшее видят корабль уже после пересчёта.
        let recount = || {
            let r = fear::recount(v, s);
            let mut after = s.clone();
            r.apply(&mut after);
            (r, after)
        };
        match if s.player.is_some() {
            LABEL_RANGER
        } else {
            s.look.label
        } {
            LABEL_RANGER => {
                let (r, _) = recount();
                let yes = r.fear
                    || weak(bargain.weak_ranger)
                    || m > lerp_clamped(pct, 0.0, share(1), 100.0, share(3));
                (yes, Some(r))
            }
            LABEL_TRANSPORT => {
                let (r, _) = recount();
                let yes = r.fear
                    || weak(bargain.weak_ship)
                    || m > lerp_clamped(pct, 0.0, share(1), 100.0, share(4));
                (yes, Some(r))
            }
            LABEL_PIRATE
                if s.owner == OWNER_PIRATES
                    && !i_pirate
                    && i_usual
                    && side == Some(SIDE_PIRATES)
                    && !faction
                    && i.ai.system_wins[1] > 0 =>
            {
                (m > bargain.conflict * wealth / bargain.wealth_div, None)
            }
            LABEL_PIRATE => {
                let (r, after) = recount();
                let yes = r.fear
                    || (accepts_ransom(v, &after, i) && weak(bargain.weak_ship))
                    || m > lerp_clamped(pct, 0.0, share(1), 100.0, share(5));
                (yes, Some(r))
            }
            LABEL_MILITARY
                if i_pirate
                    && i_usual
                    && side == Some(SIDE_COALITION)
                    && i.ai.system_wins[2] > 0 =>
            {
                (m > bargain.conflict * wealth / bargain.wealth_div, None)
            }
            LABEL_MILITARY => (m > wealth / bargain.wealth_div, None),
            _ => (false, None),
        }
    }

    /// Согласие `k` на «мир» с `me` за `sum`: у пирата —
    /// добавки пирата ([`Self::pirate_extras`]), у рейнджера клана — очки, затем деньги `me → k` и перемирие `k` с `me`; у военного — деньги,
    /// перемирие, затем добавки военного ([`Self::military_extras`]); у прочих — деньги и перемирие. `pay` — снять сумму
    /// с `me` (у NPC-предлагающего выкуп она уже снята в его решении); `rerun` — сутки заново у военного, который
    /// следовал за `me` (между сутками — да, внутри применения решений звезды — нет).
    pub(crate) fn truce_deal(&mut self, me: ShipId, k: ShipId, sum: u32, pay: bool, rerun: bool) {
        let Some(label) = self.ships.get(&k).map(|s| s.look.label) else {
            return;
        };
        if label == LABEL_PIRATE {
            self.pirate_extras(me, k);
        }
        if label == LABEL_RANGER {
            self.clan_ranger_points(me, k);
        }
        if pay && let Some(i) = self.ships.get_mut(&me) {
            i.ai.money = i.ai.money.saturating_sub(sum);
        }
        if let Some(s) = self.ships.get_mut(&k) {
            s.ai.money = s.ai.money.saturating_add(sum);
        }
        self.make_truce(k, me);
        if label == LABEL_MILITARY {
            self.military_extras(me, k);
        }
        if rerun {
            self.flush_reruns();
        }
    }

    /// ДБ(k) в разговоре берётся из последнего пересчёта.
    /// Прямые пороги клана и военных в `truce_answer` зависят от текущего богатства.
    fn talk_wealth_share(&self, s: &Ship, k: usize) -> f64 {
        crate::ai::extort::wealth_share(
            &self.rules.balance.factors,
            f64::from(self.ship_measures(s).wealth),
            k,
        )
    }

    /// «Мир за деньги»: торг с суммой `min(деньги, ДБ(3) игрока)`.
    fn truce_open(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        let i = &self.ships[&me];
        let start = f64::from(i.ai.money).min(self.talk_wealth_share(i, 3));
        self.truce_show(me, k, start as u32)
    }

    /// Показ торга «мира» с суммой `sum` — вход, «меньше», «больше»: перемирие уже есть — только
    /// «выход»; отказ по принадлежности — меню; проба даром — перемирие сразу; иначе торг.
    fn truce_show(&mut self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        if self.truced(me, k) {
            let t = self.ship_says(i, s, "Talk.Truce.WeAlreadyHavePact");
            return self.say_exit(me, k, t);
        }
        if let Some(key) = self.truce_refusal(i, s) {
            return self.refuse_menu(me, k, key);
        }
        let agrees = self.truce_reply(me, k, 0) == Some(true);
        self.truce_activity(me, k, agrees);
        if agrees {
            self.truce_deal(me, k, 0, true, true);
            let t = self.ship_says(
                &self.ships[&me],
                &self.ships[&k],
                "Talk.Truce.ComputerOkWithoutMoney",
            );
            return self.say_exit(me, k, t);
        }
        self.truce_bargain(me, k, sum)
    }

    fn truce_bargain(&self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let line = |key: &str, act: ShipAct| ShipLine {
            text: self
                .player_says(i, s, key)
                .replace("<Money>", &yellow(&sum.to_string())),
            act,
        };
        let money = i.ai.money;
        let mut answers = Vec::new();
        if money > 0 {
            answers.push(line("Talk.Truce.PlayerSendSum", ShipAct::TruceSum));
            if sum / self.rules.balance.bargaining.bargain > self.rules.balance.bargaining.truce_min
            {
                answers.push(line("Talk.Truce.PlayerLess", ShipAct::TruceLess));
            }
            if money > sum {
                answers.push(line("Talk.Truce.PlayerMore", ShipAct::TruceMore));
            }
        } else {
            answers.push(line("Talk.Truce.PlayerNotHaveMoney", ShipAct::Cancel));
        }
        answers.push(line("Talk.Cancel", ShipAct::Cancel));
        ShipTalk {
            ship: k,
            text: self.ship_says(i, s, "Talk.Truce.ComputerAsk"),
            answers,
            money: sum,
            scripted: false,
            trade: false,
            planet: None,
            peer: false,
        }
    }

    fn truce_sum(&mut self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        let kind = crate::hail::sender_kind(&self.ships[&k]);
        let sum = sum.min(self.ships[&me].ai.money);
        let reply = self.truce_reply(me, k, sum);
        self.truce_activity(me, k, reply == Some(true));
        match reply {
            None => return self.say_menu(me, k, "Talk.Truce.WeAlreadyHavePact"),
            Some(false) => return self.say_menu(me, k, &format!("Talk.Truce.{kind}No")),
            Some(true) => {}
        }
        self.truce_deal(me, k, sum, true, true);
        let t = self.ship_says(
            &self.ships[&me],
            &self.ships[&k],
            &format!("Talk.Truce.{kind}Ok"),
        );
        self.say_exit(me, k, t)
    }

    /// Рейнджер `k` владельца 7, согласившийся на «мир» с `me`, — пиратские очки: платит рейнджер или игрок — 2, транспорт
    /// — 1, прочие — 0.
    fn clan_ranger_points(&mut self, me: ShipId, k: ShipId) {
        let rates = &self.rules.balance.extortion_rates;
        let points = match self.ships.get(&me) {
            Some(i) if i.player.is_some() || i.look.label == LABEL_RANGER => rates.ranger_points,
            Some(i) if i.look.label == LABEL_TRANSPORT => rates.trader_points,
            _ => 0,
        };
        if points > 0
            && let Some(s) = self.ships.get_mut(&k)
            && s.owner == OWNER_PIRATES
        {
            self.rules.balance.rank.add_pirate_points(s, points);
        }
    }

    /// Добавки согласия пирата `k` на «мир» с `me`, по порядку: `me` больше не
    /// «похищен кланом»; `k` — владелец 7, его звезда под пиратами без своей фракции и у `me` есть победы над пиратами
    /// здесь (`system_wins[1]`) — они обнуляются, и все обычные корабли звезды с владельцем 7 (по списку звезды)
    /// заключают перемирие с `me`; `me` — рейнджер — отношение главной пиратской к нему +10 правилом планеты, если её
    /// владелец — пираты. Торговая активность +1 — в [`Self::truce_activity`] (у NPC — в `extort::ransom`).
    pub(crate) fn pirate_extras(&mut self, me: ShipId, k: ShipId) {
        let Some(s) = self.ships.get(&k) else {
            return;
        };
        let (star, owner) = (s.star, s.owner);
        let pirate_star = self
            .stars
            .get(&star)
            .is_some_and(|x| x.ai.control[0] == SIDE_PIRATES && !x.ai.faction);
        let Some(i) = self.ships.get_mut(&me) else {
            return;
        };
        i.ai.kidnapped = false;
        let ranger = i.ship_type == 1;
        if owner == OWNER_PIRATES && pirate_star && i.ai.system_wins[1] > 0 {
            i.ai.system_wins[1] = 0;
            let clan: Vec<ShipId> = View::new(self)
                .ships_in(star)
                .iter()
                .filter_map(|id| self.ships.get(id))
                .filter(|x| x.id != me && ordinary(x) && x.owner == OWNER_PIRATES)
                .map(|x| x.id)
                .collect();
            for c in clan {
                self.make_truce(c, me);
            }
        }
        if ranger
            && let Some(m) = self.main_pirate_planet()
            && self
                .planets
                .get(&m)
                .is_some_and(|p| p.owner == OWNER_PIRATES)
        {
            self.player_relation_add(m, me, self.rules.balance.bargaining.pirate_planet);
        }
    }

    /// Добавки согласия военного `k` на «мир» с `me`, после денег и перемирия:
    /// победы `me` над «обычными» здесь (`system_wins[2]`) := 0; `me` — рейнджер — военные звезды по списку звезды с той
    /// же родной планетой снимают с него вражду и цели орудий (враг `me` — такой военный — снимается), отношение к нему
    /// +30 (правило корабля: запись родной планеты); следовавший за `me` — приказ «нет» и сутки заново (очередь
    /// [`World::flush_reruns`]; на пути NPC — в конце решений звезды).
    pub(crate) fn military_extras(&mut self, me: ShipId, k: ShipId) {
        let Some(s) = self.ships.get(&k) else {
            return;
        };
        let (star, home) = (s.star, s.ai.home);
        let Some(i) = self.ships.get_mut(&me) else {
            return;
        };
        i.ai.system_wins[2] = 0;
        if i.ship_type == 1 {
            let mil: Vec<ShipId> = crate::ai::view::View::new(self)
                .ships_in(star)
                .iter()
                .filter_map(|id| self.ships.get(id))
                .filter(|x| x.id != k && x.look.label == LABEL_MILITARY && x.ai.home == home)
                .map(|x| x.id)
                .collect();
            for c in mil {
                if let Some(x) = self.ships.get_mut(&me)
                    && x.ai.enemy == c
                {
                    x.ai.enemy = 0;
                }
                let followed = self.ships.get_mut(&c).is_some_and(|x| {
                    if x.ai.enemy == me {
                        x.ai.enemy = 0;
                    }
                    for it in &mut x.gear.equipment {
                        if it.target == (crate::targets::TARGET_SHIP, me) {
                            it.target = (0, 0);
                        }
                    }
                    stop_following(x, me)
                });
                self.bump_relation(c, me, 30);
                // Сутки заново — только у следовавшего за игроком.
                if followed && !self.ai.rerun.contains(&c) {
                    self.ai.rerun.push(c);
                }
            }
        }
    }

    /// Торговая активность игрока за «мир»: с рейнджером и транспортом — +1
    /// при каждом ответе на сумму (проба даром, торг после «меньше» и «больше», предложение); с пиратом и военным — +1,
    /// если он согласился.
    fn truce_activity(&mut self, me: ShipId, k: ShipId, agrees: bool) {
        let add = match self.ships.get(&k).map_or(0, |s| s.look.label) {
            LABEL_RANGER | LABEL_TRANSPORT => true,
            LABEL_PIRATE | LABEL_MILITARY => agrees,
            _ => false,
        };
        if add && let Some(i) = self.ships.get_mut(&me) {
            crate::rank::add_activity(i, crate::rank::TRADER, 1);
        }
    }

    /// Обида корабля `k` на «плати»: отношение к рейнджеру `me`, родной планеты к нему, его пиратская активность.
    /// Игрок `k` обижается как рейнджер.
    pub(crate) fn offend(&mut self, me: ShipId, k: ShipId) {
        let Some(s) = self.ships.get(&k) else {
            return;
        };
        let Some((rel, home, act)) = self.offense(s) else {
            return;
        };
        let home_planet = s.ai.home;
        if rel != 0 {
            self.bump_relation(k, me, rel);
        }
        self.bump_planet(home_planet, me, home);
        if let Some(i) = self.ships.get_mut(&me) {
            crate::rank::add_activity(i, crate::rank::PIRATE, act);
        }
    }

    /// Цена обиды корабля `s` на рейнджера ([`Self::offend`]): отношение, отношение родной планеты, активность рейнджеру.
    pub(crate) fn offense(&self, s: &Ship) -> Option<(i32, i32, u8)> {
        let label = if s.player.is_some() {
            LABEL_RANGER
        } else {
            s.look.label
        };
        Some(match label {
            LABEL_RANGER => (
                -self.rules.balance.bargaining.offense,
                -self.rules.balance.bargaining.home_fine,
                self.rules.balance.bargaining.ranger_activity,
            ),
            LABEL_TRANSPORT => (
                -self.rules.balance.bargaining.offense,
                -self.rules.balance.bargaining.merchant_fine,
                self.rules.balance.bargaining.merchant_activity,
            ),
            LABEL_PIRATE => (
                -self.rules.balance.bargaining.offense,
                -self.rules.balance.bargaining.pirate_fine,
                self.rules.balance.bargaining.pirate_activity,
            ),
            LABEL_MILITARY => (
                0,
                -self.rules.balance.bargaining.home_fine,
                self.rules.balance.bargaining.military_activity,
            ),
            _ => return None,
        })
    }

    /// Отказы «плати» до торга: ключ отказа или `None`. Военный — как все, только «может оторваться» у
    /// него не проверяется.
    fn pay_refusal(&self, me: ShipId, k: ShipId) -> Option<String> {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let kind = crate::hail::sender_kind(s);
        if self.truced(me, k) || self.extorted_lately(me, k) {
            return Some("Talk.Money.WeAlreadyHavePact".into());
        }
        let v = View::new(self);
        // Выкуп принимается от игрока или от любого из его списка пиратов-напарников.
        let mates = crate::ship_deal::pirate_mate_list(self, me)
            .into_iter()
            .filter_map(|id| self.ships.get(&id));
        let accepts =
            accepts_ransom(&v, s, i) || mates.into_iter().any(|m| accepts_ransom(&v, s, m));
        if !accepts {
            return Some(format!("Talk.Money.{kind}No"));
        }
        (s.look.label != LABEL_MILITARY
            && crate::ai::extort::can_hide(&v, &self.with_shown_path(s), i))
        .then(|| format!("Talk.Money.{kind}LongDistance"))
    }

    /// «Плати»: торг с суммой `(ДБ(3) корабля + ДБ(3) игрока) div 2`.
    fn pay_open(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        let both = self.pay_base(me, k);
        self.pay_show(me, k, (both / self.rules.balance.bargaining.pay_div) as u32)
    }

    /// Показ торга «плати» с суммой `sum` — вход, «меньше», «больше»: отказ — обида и меню; иначе торг.
    fn pay_show(&mut self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        if let Some(key) = self.pay_refusal(me, k) {
            self.offend(me, k);
            return self.say_menu(me, k, &key);
        }
        self.pay_bargain(me, k, sum)
    }

    /// `ДБ(3)` корабля + `ДБ(3)` игрока.
    fn pay_base(&self, me: ShipId, k: ShipId) -> f64 {
        self.talk_wealth_share(&self.ships[&k], 3) + self.talk_wealth_share(&self.ships[&me], 3)
    }

    fn pay_bargain(&self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let line = |key: &str, act: ShipAct| ShipLine {
            text: self
                .player_says(i, s, key)
                .replace("<Money>", &sum.to_string()),
            act,
        };
        let mut answers = vec![line("Talk.Money.PlayerSendSum", ShipAct::PaySum)];
        if sum / self.rules.balance.bargaining.bargain > self.rules.balance.bargaining.pay_min {
            answers.push(line("Talk.Money.PlayerLess", ShipAct::PayLess));
        }
        if self.rules.balance.bargaining.pay_max * self.pay_base(me, k)
            >= self.rules.balance.bargaining.pay_step * f64::from(sum)
        {
            answers.push(line("Talk.Money.PlayerMore", ShipAct::PayMore));
        }
        answers.push(line("Talk.Cancel", ShipAct::Cancel));
        ShipTalk {
            ship: k,
            text: self.ship_says(i, s, "Talk.Money.ComputerAsk"),
            answers,
            money: sum,
            scripted: false,
            trade: false,
            planet: None,
            peer: false,
        }
    }

    /// Требование `sum`: обида, затем уже договорились, отказы и платёж; затем текст и меню. Военный «уже договорились» на деньги и груз не
    /// отвечает — всегда отказ.
    fn pay_sum(&mut self, me: ShipId, k: ShipId, sum: u32) -> ShipTalk {
        self.offend(me, k);
        if self.ships[&k].look.label != LABEL_MILITARY && self.pact(me, k) {
            let key = if self.ships[&k].look.label == LABEL_RANGER {
                "Talk.Truce.WeAlreadyHavePact"
            } else {
                "Talk.Money.WeAlreadyHavePact"
            };
            return self.say_menu(me, k, key);
        }
        self.demand(me, k, false, sum)
    }

    /// «Груз»: обида при любом ответе; уже договорились —
    /// текст и меню; иначе ответ корабля.
    fn goods_open(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        self.offend(me, k);
        if self.ships[&k].look.label != LABEL_MILITARY && self.pact(me, k) {
            return self.say_menu(me, k, "Talk.Goods.WeAlreadyHavePact");
        }
        self.demand(me, k, true, 0)
    }

    /// Ответ корабля на требование игрока (деньги `sum` или груз) по правилу вымогательства; согласие — деньги игроку или выброс товара, перемирие игрока с кораблём, день
    /// вымогательства; рейнджер, отдавший деньги или груз, — торговая активность +4 (`apply_extortion`).
    /// Обида — до ответа, у вызывающих. Затем текст ответа и меню.
    fn demand(&mut self, me: ShipId, k: ShipId, goods: bool, sum: u32) -> ShipTalk {
        let (x, why) = {
            let v = View::new(self);
            crate::ai::extort::talk_demand(&v, &self.ships[&me], &self.ships[&k], goods, sum)
        };
        let kind = crate::hail::sender_kind(&self.ships[&k]);
        let block = if goods { "Goods" } else { "Money" };
        let key = match why {
            "Ok" => format!("Talk.{block}.{kind}Ok"),
            "NotMoney" => "Talk.Money.AnswerNotMoney".into(),
            "NotGoods" => "Talk.Goods.AnswerNotGoods".into(),
            w => format!("Talk.{block}.{kind}{w}"),
        };
        if why == "Ok" {
            crate::ai::apply_extortion_now(self, &x, None);
            if let Some(n) = x.items.last() {
                self.ai.next_item_id = self.ai.next_item_id.max(n.id.wrapping_add(1));
            }
            // С пиратской лицензией — 90 % на руки, 10 % в счёт лицензии.
            // Очки пирата и «похищен кланом» — в итоге вымогательства.
            let hand = self.ransom_income(me, k, x.money, true);
            if let Some(i) = self.ships.get_mut(&me) {
                i.ai.money = i.ai.money.saturating_add(hand);
            }
            let worth = if goods {
                x.items.iter().map(|i| i.price).sum()
            } else {
                x.money as i32
            };
            if let Some(victim) = self.ships.get(&k) {
                let what = if goods { "Goods" } else { "Money" };
                self.ai.events.push(crate::aidata::GalaxyEvent {
                    kind: format!("PlayerExtorts{what}"),
                    day: self.day as i32,
                    data: vec![
                        worth,
                        victim.ship_type,
                        victim.star as i32,
                        k as i32,
                        victim.owner,
                    ],
                    texts: vec![victim.name.clone(), victim.ai.type_key.clone()],
                });
            }
            if !goods {
                self.set_talk_sound(me, "Sound.Sell");
            }
            self.make_truce(me, k);
            if goods && let Some(s) = self.ships.get_mut(&k) {
                s.ai.cargo_pact = me;
            }
            self.add_pact(me, k);
            // Удачное вымогательство денег или груза.
            self.ach_add(me, "ROBBER", 1);
        }
        self.say_menu(me, k, &key)
    }

    /// «Атакуй <цель>» и выбор цели из списка «атакуй вместе»: ответ корабля как кандидата просьбы о помощи; «да» — совместная атака, у напарника — ещё «приказ всем?».
    /// После любого другого ответа — только «выход».
    fn ask_attack(&mut self, me: ShipId, k: ShipId, t: ShipId) -> ShipTalk {
        let there = self.ships.get(&t).is_some_and(|x| {
            x.star == self.ships[&k].star && in_open_space(x) && !matches!(x.ai.target_limit, 1 | 2)
        });
        if !there {
            return self.greet_menu(me, k);
        }
        // Страх пересчитан, цель — не цель приказа собеседника: только «выход», ни обиды цели,
        // ни активности.
        let afraid = self.recount_fear(k);
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        if afraid && s.ai.partner != me && ordered_ship(s) != Some(t) {
            let text = self.ship_says(i, s, "Talk.Attack.ComputerInFear");
            return self.say_exit(me, k, text);
        }
        // До ответа и при любом ответе: обида цели на игрока, затем активность карьеры.
        if help::slighted(&self.ships[&t]) {
            self.slight(t, me);
        }
        let (career, n) = help::asked_activity(
            &self.rules.balance.assistance,
            &self.ships[&t],
            &self.ships[&k],
        );
        if let Some(i) = self.ships.get_mut(&me) {
            crate::rank::add_activity(i, career, n);
        }
        let target = &self.ships[&t];
        let target_name = target.name.clone();
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let partner = s.ai.partner == me;
        let v = View::new(self);
        let ans = if partner {
            HelpAnswer::Ok
        } else {
            help::answer(&v, i, target, s)
        };
        let key = ans.key(crate::hail::sender_kind(s));
        let text = self
            .ship_says(i, s, &key)
            .replace("<Target>", &yellow(&target_name));
        match ans {
            HelpAnswer::Ok => {
                self.joint_attack(k, me, t);
                let ids = vec![k as i32, t as i32];
                self.galaxy_event("PlayerTalkedShipIntoAttacking", ids, Vec::new());
                if partner {
                    self.mate_question(me, k, crate::ship_deal::MateOrder::Attack(t), text)
                } else {
                    self.say_exit(me, k, text)
                }
            }
            _ => self.say_exit(me, k, text),
        }
    }

    /// «Атакуй вместе»: страх, недоверие, занятость — текст и меню; цель есть — «готов атаковать» и список
    /// целей; иначе — «кого?» и список целей.
    fn together(&mut self, me: ShipId, k: ShipId) -> ShipTalk {
        // Один проход по угрозам. Он может сменить врага ещё до проверки доверия.
        let afraid = self.recount_fear(k);
        let partner = self.ships[&k].ai.partner == me;
        if afraid && !partner {
            return self.refuse_menu(me, k, "Talk.Attack.ComputerInFear");
        }
        if self.is_my_drone(me, k) {
            return self.drone_together(me, k);
        }
        let (i, s) = (&self.ships[&me], &self.ships[&k]);
        let v = View::new(self);
        let target = ordered_ship(s).and_then(|id| self.ships.get(&id));
        let refused = if s.look.label == LABEL_DOMINATOR || relation(&v, s, i) < 30 {
            Some("Suspect")
        } else if (!partner && s.look.label != LABEL_MILITARY && help::pinned(s))
            || target.is_some_and(|e| {
                level(relation(&v, s, e)) != 0
                    || matches!(e.ai.target_limit, 1 | 2)
                    || self.ship_aimable(i, e.id).is_err()
            })
        {
            Some("HaveBusiness")
        } else {
            None
        };
        if let Some(why) = refused {
            let key = format!("Talk.Attack.{}{why}", crate::hail::sender_kind(s));
            return self.refuse_menu(me, k, &key);
        }
        // Полное имя цели со ссылкой.
        let text = match target {
            Some(e) => self
                .ship_says(i, s, "Talk.Attack.ComputerReadyAttack")
                .replace("<Target>", &yellow(&self.full_ship_link(i, e))),
            None => self.ship_says(i, s, "Talk.Attack.ComputerAsk"),
        };
        let mut list = self.radar_ships(i, s);
        list.retain(|id| !matches!(self.ships[id].ai.target_limit, 1 | 2));
        let mut answers: Vec<ShipLine> = list
            .into_iter()
            .filter(|x| self.ships[x].ai.partner != me)
            .map(|x| ShipLine {
                text: self.full_ship_link(i, &self.ships[&x]),
                act: ShipAct::TogetherOn(x),
            })
            .collect();
        answers.push(ShipLine {
            text: self.player_says(i, s, "Talk.Cancel"),
            act: ShipAct::Cancel,
        });
        answers.push(ShipLine {
            text: self.player_says(i, s, "Talk.Exit"),
            act: ShipAct::Exit,
        });
        ShipTalk {
            ship: k,
            text,
            answers,
            money: 0,
            scripted: false,
            trade: false,
            planet: None,
            peer: false,
        }
    }

    // ---------------------------------------------------------------- разговор скрипта

    /// Реплика `n` скрипта номер `i` с кораблём `k`: ответ `main` сразу, без щелчка,
    /// дописывает встроенное меню разговора; `exit~`, `takeoff~`, `fastexit~` — строки «- подпись».
    pub(crate) fn ship_script_reply(
        &mut self,
        me: ShipId,
        i: usize,
        k: ShipId,
        n: i32,
    ) -> ShipTalk {
        let file = self.ai.scripts.scripts.get(i).map(|r| r.file.clone());
        let code = file
            .and_then(|f| self.script_code.get(&f).cloned())
            .and_then(|c| c.replies.get(usize::try_from(n).ok()?).cloned());
        let Some(code) = code else {
            self.script_log
                .push(format!("разговор с {k}: нет реплики {n}"));
            if k == 0 {
                return self.say_exit(me, me, String::new());
            }
            let g = self.entry_text(me, k);
            return self.base_menu(me, k, g);
        };
        let start = DialogBuf {
            reply: n,
            ..DialogBuf::default()
        };
        let buf = self
            .with_talk_code(TalkCode::Space, |w| w.run_block(i, &code, k, Some(start)))
            .unwrap_or_default();
        self.script_flow.ruled = true;
        let me_ship = &self.ships[&me];
        // У планеты ветки словаря нет — своя.
        let k_ship = self.ships.get(&k).unwrap_or(me_ship);
        let exit_text = format!("- {}", self.player_says(me_ship, k_ship, "Talk.Exit"));
        let mut main = false;
        let mut answers: Vec<ShipLine> = Vec::new();
        for (choice, rules) in buf.answers.into_iter().zip(buf.rules) {
            let line = match choice {
                DialogChoice::Inject(inj) => inj.ship_line(),
                DialogChoice::Answer(a, text) => {
                    let (special, label) = special_of(&text, Window::Space);
                    if special == Special::Main {
                        main = true;
                        continue;
                    }
                    let text = match label {
                        Some(l) => format!("- {}", prep_text(&l)),
                        None if matches!(special, Special::Block | Special::Snap) => String::new(),
                        None if matches!(
                            special,
                            Special::Exit | Special::TakeOff | Special::FastExit
                        ) =>
                        {
                            exit_text.clone()
                        }
                        None => "- ".to_string(),
                    };
                    ShipLine {
                        text,
                        act: ShipAct::Script {
                            script: i,
                            answer: a,
                            special,
                        },
                    }
                }
            };
            // Под правилами `AddDialogBlock`, которые стояли, когда код добавил строку.
            let mut one = vec![line];
            self.block_ship_lines_by(&rules, me, k, &mut one);
            answers.append(&mut one);
        }
        // `main` — сразу «вход» заново под текстом реплики: признак «шла реплика скрипта» снят, пока её не даст новая. Встроенного меню у планеты нет.
        if main && k != 0 {
            self.talk_nest += 1;
            let mut t = if self.talk_nest <= crate::talk::MENU_NEST {
                self.with_talk_code(TalkCode::Space, |w| w.talk_start(me, k, Some(buf.text)))
            } else {
                self.talk_menu(me, k, buf.text)
            };
            self.talk_nest -= 1;
            answers.append(&mut t.answers);
            return ShipTalk { answers, ..t };
        }
        ShipTalk {
            ship: k,
            text: buf.text,
            answers,
            money: 0,
            scripted: true,
            trade: false,
            planet: None,
            peer: false,
        }
    }

    /// Ответ скрипта в космосе: код выбора, затем реплика; `main` — последний текст и
    /// меню; `exit~`, `takeoff~` и переходы — код выбора и закрытие окна (`None`), `fastexit~` — закрытие без кода.
    /// `EndGame`, `CustomWin`, `CustomLose` в коде `exit~`, `takeoff~`, `exit_end~` конца игры не дают: следующим экраном
    /// снова ставится карта. Планета (`k` = 0): встроенного разговора нет, `main` и `restart` закрывают окно.
    fn ship_script_answer(
        &mut self,
        me: ShipId,
        k: ShipId,
        script: usize,
        answer: u32,
        special: Special,
        talk: &ShipTalk,
    ) -> Option<ShipTalk> {
        if special == Special::Block {
            // Прежнее окно: правила к его строкам применены, когда их добавляли.
            self.script_flow.ruled = true;
            return self
                .players
                .values()
                .find(|p| p.ship == me)?
                .ship_talk
                .clone();
        }
        if special == Special::FastExit {
            return None;
        }
        let planet = talk.planet.is_some();
        if special == Special::Main {
            if planet {
                return None;
            }
            // «Вход» снимает признак «шла реплика скрипта»: ставит его только новая реплика.
            let previous = talk.text.clone();
            return Some(
                self.with_talk_code(TalkCode::Space, |w| w.talk_start(me, k, Some(previous))),
            );
        }
        {
            let end = matches!(&special, Special::Screen(w) if w == "exit_end");
            let map = end || matches!(special, Special::Exit | Special::TakeOff);
            let old = std::mem::replace(&mut self.script_flow.no_end, map.then_some(None));
            let buf = self.with_talk_code(TalkCode::Space, |w| w.run_choose(script, k, answer));
            let asked = std::mem::replace(&mut self.script_flow.no_end, old).flatten();
            match special {
                Special::Normal | Special::Snap if buf.reply >= 0 => {
                    return Some(self.ship_script_reply(me, script, k, buf.reply));
                }
                Special::Normal | Special::Snap => self
                    .script_log
                    .push(format!("разговор с {k}: ответ {answer} без DChange")),
                // `exit_end` — выход и конец игры с причиной 4; код поставил другую — конца нет.
                Special::Screen(_) if end => {
                    if asked.is_none_or(|r| r == 4) {
                        self.end_game(4, None);
                    }
                    return None;
                }
                // `restart` — разговор заново целиком, с приветствием.
                Special::Screen(w) if w == "restart" && !planet => {
                    return Some(
                        self.with_talk_code(TalkCode::Space, |w| w.talk_start(me, k, None)),
                    );
                }
                Special::Exit | Special::TakeOff | Special::Screen(_) => return None,
                _ => {}
            }
        }
        if planet {
            return None;
        }
        let g = self.entry_text(me, k);
        let mut t = self.ship_menu3(me, k, g, true);
        t.scripted = true;
        Some(t)
    }
}
