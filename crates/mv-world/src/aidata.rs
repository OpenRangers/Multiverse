//! Поля мира для решений ИИ: то, что слепок схемы 4 кладёт сверх движения.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

impl AiShip {
    pub(crate) fn truce_with(&self, ship: u32) -> bool {
        self.truce == ship || self.player_truces.contains(&ship)
    }

    pub(crate) fn clear_truces(&mut self) {
        self.truce = 0;
        self.player_truces.clear();
    }

    /// «В тюрьме ли корабль»: у игрока — флаг, у рейнджера-NPC и пирата — срок > 0.
    pub fn jailed(&self) -> bool {
        self.in_prison || self.prison > 0
    }
}

/// Показатели корабля на момент последнего полного пересчёта.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShipMeasures {
    pub wealth: i32,
    pub strength: f32,
    pub wealth_share: f32,
    pub strength_share: f32,
    pub average_share: f32,
    /// Свободное место трюма: с ним магазин снаряжения сравнивает вес предмета у игрока, а первый
    /// вызов `ShipRefit` — вес предложений. В старых сохранениях есть только у игрока.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free: Option<i32>,
    /// Коэффициент защиты: по нему выбирают цель перехватчики. В
    /// старых сохранениях его нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defense: Option<f32>,
}

/// Корабль: состояние генератора, связи, трюм, карьера.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiShip {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measures: Option<ShipMeasures>,
    /// Игрок: планеты, на которые он садился в движке.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub landed: std::collections::BTreeSet<u32>,
    /// Ключ своего названия типа; такие военные не идут в квоту флагманов.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub type_key: String,
    /// Игрок летит с военной базой к врагу: база и звезда, откуда летит; 0 — нет.
    #[serde(default, skip_serializing_if = "is_zero_pair")]
    pub wb_ride: (u32, u32),
    /// Скорость дня пересчитать: живёт до начала
    /// движения звезды. Флаг, поставленный после движения (сброс перегруза на посадке в сутках планет), доживает до
    /// следующих суток — поэтому пишется в слепок.
    #[serde(default)]
    pub speed_recalc: bool,
    /// Состояние ГПСЧ корабля.
    pub rng: u32,
    pub home: u32,
    pub last_planet: u32,
    /// День, когда корабль отдал игроку деньги или груз.
    #[serde(default)]
    pub tribute_day: i32,
    pub last_station: u32,
    /// Базовые узлы рейнджера — нод-счёт в центрах рейнджеров.
    #[serde(default)]
    pub base_nodes: i32,
    /// Запас программ 0…11.
    #[serde(default)]
    pub programs: [i32; 12],
    /// Награды (ордена) по порядку получения, не больше 255, и число видимых.
    #[serde(default)]
    pub rewards: Vec<u8>,
    #[serde(default)]
    pub rewards_visible: i32,
    /// Ожидающая церемония освобождения: планета (0 — нет) и вклад.
    #[serde(default)]
    pub ceremony: (u32, i32),
    /// Станция «спонсирована» модернизацией.
    #[serde(default)]
    pub sponsored: bool,
    /// Станция: режим обновления магазина: 0 — всё, 1 — ничего, 2 — только
    /// снаряжение (рынок стоит), 3 — только товары (снаряжение стоит); пишет `NoShopUpdate`.
    #[serde(default)]
    pub shop_mode: u8,
    /// Станция: скрипт запретил стыковку.
    #[serde(default)]
    pub no_landing: bool,
    /// Игрок: сколько раз сменил подданство на пиратской базе.
    #[serde(default)]
    pub nation_changes: u32,
    /// Игрок: достижения в партии — полученные и счётчики ([`crate::achievements`]).
    #[serde(
        default,
        skip_serializing_if = "crate::achievements::Achievements::is_empty"
    )]
    pub achievements: crate::achievements::Achievements,
    /// Банк игрока — кредит и вклад бизнес-центров.
    #[serde(default)]
    pub bank: Bank,
    /// Полисы игрока: [`POLICY_MED`] медполис, пиратская лицензия — [`LICENSE_TICKS`] сколько суток
    /// ещё действует, [`LICENSE_MONEY`] деньги лицензии (кредит услуг базы `CB`), [`LICENSE_WAIT`] начисленное за
    /// сутки и ещё не зачтённое.
    #[serde(default)]
    pub policies: [i32; 4],
    /// Причина гибели за эти сутки: [`DEATH_BEAM`] и далее; 0 — не
    /// записана. Пишет бой при смертельном попадании; игрок забирает её при гибели.
    #[serde(default)]
    pub death_cause: u8,
    /// Звезда перелёта «по очереди», купленного на базе `CB`.
    #[serde(default)]
    pub route_star: u32,
    /// День последнего заказа военной операции игроком.
    #[serde(default)]
    pub war_op_day: u32,
    pub enemy: u32,
    pub truce: u32,
    /// У NPC в партии несколько игроков могут заключить перемирие до одного взлёта или перелёта.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub player_truces: Vec<u32>,
    /// Кому отдали груз до следующего взлёта.
    #[serde(default)]
    pub cargo_pact: u32,
    pub partner: u32,
    pub partner_days: u32,
    /// Приказ «абсолютный» (его не переписывают обычные ветви).
    pub absolute: bool,
    /// Вспомогательная точка расталкивания: последняя записанная. В `.sav` её нет — у нового
    /// корабля и у загруженного из сейва игры (0, 0); своё сохранение её держит: загрузка посреди партии мир не меняет.
    #[serde(default, skip_serializing_if = "no_point")]
    pub rep: (f64, f64),
    pub script_absolute: u8,
    pub kidnapped: bool,
    pub days_docked: i32,
    pub no_player_days: u16,
    /// Номер точки маршрута группы военных.
    pub group_step: u16,
    pub last_day: i32,
    pub money: u32,
    /// Сглаженная оценка богатства.
    pub wealth: i32,
    /// Остальные сглаженные оценки: снаряжение `Э`, доля денег `Д`, доля
    /// свободного места `С`, чувствительность к цене `Ч`.
    #[serde(default)]
    pub smooth: [f64; 4],
    /// Сглаженная скорость врагов.
    #[serde(default)]
    pub enemy_speed: i32,
    /// Своя сглаженная скорость из записи корабля.
    #[serde(default)]
    pub smooth_speed: i32,
    /// Трюм по товарам 0–7: количество, сумма стоимости, куплено, сумма покупки.
    pub cargo: [crate::model::CargoSlot; 8],
    /// Тюремный срок рейнджера или независимого пирата.
    pub prison: u32,
    /// Рейнджер «вне рейтинга».
    pub unrated: bool,
    /// Давление набега пирата.
    pub pressure: f64,
    /// Страх последнего пересчёта: для приветствий и для ответа торговца, пирата и рейнджера на просьбу
    /// о помощи.
    /// В исходном .sav его нет. Сразу после загрузки разговор идёт без страха.
    #[serde(default)]
    pub in_fear: bool,
    /// Вид транспорта (0 торговец, 1 лайнер, 2 дипломат) или военного (0 обычный, 1 флагман).
    pub sub_kind: u8,
    /// Альфа и шаг за кадр, только для показа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_visibility: Option<(f32, f32)>,
    /// Действия «надеть» и «снять» раскладок рабочей копии корабля и её продажи;
    /// забирает тот, кто заносит копию в мир ([`crate::World::wear_replay`]). Пусто, если таких кодов в мире нет.
    #[serde(skip)]
    pub(crate) wear_log: crate::act_places::WearLog,
    pub career: [u8; 3],
    pub advance: [u8; 3],
    /// Ожидающая активность карьер 0…100: торговец, пират, воин.
    #[serde(default)]
    pub activity: [u8; 3],
    /// «Торговля»: баланс потерь, торговый опыт игрока, доход с контрабанды.
    #[serde(default)]
    pub trade: [i32; 3],
    pub preference: u8,
    pub aggression: u8,
    pub pickups: Vec<u32>,
    /// Дрон-транклюкатор игрока: хозяин и флаги; у прочих — нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drone: Option<crate::drone::DroneInfo>,
    pub dropped: Vec<u32>,
    /// Очередь последнего решения для «защити». После загрузки строится заново.
    #[serde(skip)]
    pub planet_queue: Option<Vec<crate::ai::queue::Entry>>,
    /// Запас узлов доминатора.
    #[serde(default)]
    pub nodes: u16,
    /// Программа на доминаторе: день применения (0 — нет) и номер программы.
    #[serde(default)]
    pub dom_program: (i32, u8),
    /// Признак «к уничтожению»: гибель в очереди на шаге `⌊шагов/4⌋`
    /// ближайших суток звезды, без убийцы. Ставит сценарий (`ShipDestroyType`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_destroy: bool,
    /// Победы в текущей системе: над доминаторами, пиратами, «обычными», своими.
    #[serde(default)]
    pub system_wins: [u16; 4],
    /// Счётчики побед: всего, пиратов, доминаторов, освобождённых систем, мирных,
    /// военных, рейнджеров.
    #[serde(default)]
    pub wins: [i32; 7],
    /// Станция: возраст переезда, звезда и день «лететь к звезде».
    pub station_age: i32,
    pub station_fly_to: (u32, i32),
    /// Сутки прихода телепорта: сутки станции в этот день уже прошли в гипере — без тяг.
    #[serde(default)]
    pub teleport_day: u32,
    /// Станция: действует особая услуга — уникальный корабль.
    #[serde(default)]
    pub special_service: bool,
    /// Отношения к рейнджерам (по месту рейнджера в `AiWorld::ranger_ids`), положение,
    /// ограничение цели, «без разговора», навыки пилота.
    pub relations: Vec<u8>,
    pub standing: u8,
    /// Лицо пилота.
    pub face: i32,
    pub target_limit: u8,
    pub no_talk: bool,
    /// Попаданий «царапиной»: попадания игрока уроном ровно 1 по этому кораблю; на 20 — стрелку
    /// `SCRATCHDAMAGE`.
    #[serde(default)]
    pub scratches: u16,
    /// Перехватчики на этом корабле: заходов осталось и источник.
    #[serde(default)]
    pub swarm: (i32, crate::model::ShipId),
    /// Хозяин этих перехватчиков — погибший игрок партии: источника нет, оставшиеся заходы оплачены при
    /// выпуске и кончаются по одному в сутки. Бывает только при заходах > 0 и пустом источнике.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub swarm_paid: bool,
    /// Запреты скрипта: сброс груза и скан.
    #[serde(default)]
    pub no_drop: bool,
    #[serde(default)]
    pub no_scan: bool,
    /// Маска показанных подсказок новичка: бит `n` — `Tips(n)` уже был. У корабля игрока.
    #[serde(default)]
    pub tips: u32,
    pub skills: [u8; 6],
    /// Задания рейнджера, старый список заданий игрока и опыт.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quests: Vec<crate::gov::Quest>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub old_quests: Vec<crate::gov::OldQuest>,
    /// Цели игрока для ИИ: запомненные значения, пересчёт — `crate::World::refresh_aims`.
    #[serde(default, skip_serializing_if = "crate::gov::QuestAims::is_empty")]
    pub aims: crate::gov::QuestAims,
    /// Сутки последнего заказа проектов бизнес-центра 0…11: время повтора — у каждого игрока
    /// своё.
    #[serde(default)]
    pub invest_days: [i32; 12],
    /// Здоровье капитана игрока: дни и применения записей, облучение, иммунитет, источники.
    #[serde(default, skip_serializing_if = "crate::health::Health::is_empty")]
    pub health: crate::health::Health,
    /// День рождения корабля: «ветеран» разговора о старом корпусе.
    #[serde(default)]
    pub birth_day: u32,
    #[serde(default)]
    pub exp: i64,
    /// Свободный («новый») опыт, звание 0…7 и пиратское звание.
    #[serde(default)]
    pub free_exp: i64,
    #[serde(default)]
    pub rank: u8,
    /// Очки звания коалиции и пиратские очки.
    #[serde(default)]
    pub rank_points: u32,
    #[serde(default)]
    pub pirate_points: u32,
    #[serde(default)]
    pub pirate_rank: u8,
    /// Сообщения игрока: у корабля игрока сейва — из пролога.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub messages: Vec<Message>,
    /// Игрок: особые победы `[HK, BK]` — в гиперпространстве и в чёрных дырах.
    #[serde(default)]
    pub special_wins: [i32; 2],
    /// Игрок: победы над доминаторами по видам 0…7: убийство доминатора
    /// игроком — как убийцей и как помощником; распад Келлера в аркаде — вид 0.
    #[serde(default)]
    pub dom_wins: [i32; 8],
    /// Игрок: программы-награды военной базы — запас по номерам 0…11, день
    /// последней выдачи, масса убитых доминаторов (сумма размеров корпусов).
    #[serde(default)]
    pub prog_rewards: [i32; 12],
    #[serde(default)]
    pub prog_day: i32,
    #[serde(default)]
    pub dom_mass: i32,
    /// Свой облик до подмены скриптом, для снятия Chameleon после SwitchToMirrorImage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_script_graph: Option<String>,
    /// Хамелеон по сериям 0…2: заряды (покупка на
    /// пиратской базе +1) и раскрыта ли серия.
    #[serde(default)]
    pub chameleon_charges: [i32; 3],
    #[serde(default)]
    pub chameleon_revealed: [bool; 3],
    /// Логика серий из PlayerLogicChameleon.
    #[serde(default)]
    pub chameleon_logic: [i32; 3],
    /// Игрок: флаг «в тюрьме» и счётчик отсидок.
    #[serde(default)]
    pub in_prison: bool,
    /// Запрет игроку сканировать чужие корабли.
    #[serde(default)]
    pub scan_closed: bool,
    /// Общий запрет разговоров игрока, `NoTalkToShip(флаг)`.
    #[serde(default)]
    pub talk_closed: bool,
    #[serde(default)]
    pub prison_stays: u16,
    /// Игрок: опыт по источникам — доминаторы, пираты, прочие, торговля.
    #[serde(default)]
    pub exp_src: [i64; 4],
    /// Игрок: комплектации снаряжения — номера оборудования (12) и артефактов (32), 0 — пусто; и
    /// номер выбранной.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub configs: Vec<(Vec<u32>, Vec<u32>)>,
    #[serde(default)]
    pub config_sel: u8,
    /// Игрок: пираты-напарники — id кораблей: найм пирата добавляет, уход и гибель
    /// убирают.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pirate_partners: Vec<u32>,
    /// Игрок: прыжки запрещены: ставит и снимает только скрипт (`NoJump`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_jump: bool,
    /// Игрок: «разговор после хода»: > 0 — после конца хода разговор станции или
    /// правительство; 1 — вход в правительство или разговор станции сбрасывает; ≥ 2 — держит в разговоре. Ставит скрипт
    /// (`GotoGov`).
    #[serde(default, skip_serializing_if = "crate::aidata::is_zero_u8")]
    pub goto_gov: u8,
    /// Игрок: «настоящий» пират клана — строка перехода в клан на
    /// пиратской базе.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub true_clan: bool,
    /// Игрок: дни смен стороны — множитель цены за последние 365 суток.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_changes: Vec<u32>,
    /// Дни смен подданства игрока. Нет поля у прежних сохранений, пустой список — своих смен нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nation_days: Option<Vec<i32>>,
    /// Предметы «выпадут при гибели наверняка»: при гибели — в космос.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sure_drop: Vec<crate::model::GearItem>,
    /// Игрок: история планетарных боёв.
    #[serde(default, skip_serializing_if = "crate::robots::RobotHistory::is_empty")]
    pub robots: crate::robots::RobotHistory,
    /// Станция: предложение зонда — одно у каждой станции.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe_offer: Option<crate::model::GearItem>,
    /// Игрок: зонды на орбитах планет.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub satellites: Vec<crate::model::GearItem>,
    /// Игрок: бортовой журнал — «(день, текст)» по порядку.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub journal: Vec<(i32, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own_news: Vec<crate::journal::OwnNews>,
    /// Игрок: порядок ячеек полосы трюма.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hold: Vec<crate::hold_order::HoldCell>,
    /// Порог форсажа и число видимых новостей у игрока. В .sav настроек клиента нет.
    #[serde(
        default,
        skip_serializing_if = "crate::model::PilotSettings::is_default"
    )]
    pub pilot_settings: crate::model::PilotSettings,
    /// Боевые состояния: вид, сила, источник.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<crate::effects::Effect>,
    /// Особые сведения скриптов по порядку добавления;
    /// помеченные к удалению в слепок не пишутся.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        serialize_with = "crate::scripts::infos::ser_infos"
    )]
    pub infos: Vec<crate::scripts::infos::CustomInfo>,
}

/// Сообщение игрока: ключ, вид, день, текст, «прочитано».
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub key: String,
    #[serde(default)]
    pub kind: u8,
    #[serde(default)]
    pub day: i32,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub read: bool,
    /// «Вид звука»: 0 — `Sound.NewMsg`, 1 — `Sound.LiberationSystem`.
    #[serde(default, skip_serializing_if = "msg_quiet")]
    pub sound: u32,
    /// Цели: корабли 1–3 и планеты 1–3, id (0 — нет); ставит тот, кто завёл.
    #[serde(default, skip_serializing_if = "msg_no_ids")]
    pub ships: [u32; 3],
    #[serde(default, skip_serializing_if = "msg_no_ids")]
    pub planets: [u32; 3],
    /// Своя картинка значка; пусто — по виду.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pic: String,
    /// Вид сменили у самой записи, минуя «завести или обновить»: звук сообщения уже
    /// сыгран, новый вид молчит.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
}

impl Message {
    /// Сменить вид записи молча, «не прочитано»: поражение коалиции, награда за серию, конец или перезапуск скрипта.
    pub(crate) fn set_kind_silent(&mut self, kind: u8) {
        self.kind = kind;
        self.read = false;
        self.silent = true;
    }
}

fn msg_quiet(v: &u32) -> bool {
    *v == 0
}

fn msg_no_ids(a: &[u32; 3]) -> bool {
    *a == [0; 3]
}

/// Места полисов в [`AiShip::policies`].
pub const POLICY_MED: usize = 0;

/// Причины гибели игрока: луч, ракета, перехватчик, астероид, взрыв, звезда.
pub const DEATH_BEAM: u8 = 1;
pub const DEATH_MISSILE: u8 = 2;
/// Удар перехватчиков флагмана (`flagship.rs`).
pub const DEATH_INTERCEPTOR: u8 = 3;
pub const DEATH_ASTEROID: u8 = 4;
/// Взрыв предмета.
pub const DEATH_EXPLOSION: u8 = 5;
/// Жар звезды.
pub const DEATH_SUN: u8 = 6;
/// Планета игрока захвачена доминаторами, пока он на ней (`PlanetCaptured`, текст `LossInPlanet`).
pub const DEATH_PLANET: u8 = 7;
/// Погибла станция, к которой игрок пристыкован (`StationDestroyed`, текст `LossInShip`).
pub const DEATH_STATION: u8 = 8;
pub const LICENSE_TICKS: usize = 1;
pub const LICENSE_MONEY: usize = 2;
pub const LICENSE_WAIT: usize = 3;

/// Банк игрока: долг, срок долга (номер суток), просрочки, вклад, день вклада,
/// дней вклада, ставка (% годовых).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bank {
    #[serde(default)]
    pub debt: i32,
    #[serde(default)]
    pub debt_day: i32,
    #[serde(default)]
    pub overdue: i32,
    #[serde(default)]
    pub deposit: i32,
    #[serde(default)]
    pub deposit_day: i32,
    #[serde(default)]
    pub deposit_days: i32,
    #[serde(default)]
    pub rate: f32,
}

/// Справка звезды мода. Ключи могут повторяться.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StarInfo {
    pub name: String,
    pub icon: String,
    pub text: String,
    pub key: String,
    pub place: i32,
}

/// Звезда: созвездие, контроль, флаги.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiStar {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_infos: Vec<StarInfo>,
    /// Подпись на карте галактики: дописывается к имени звезды как есть.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub map_label: String,
    /// Последняя статистика для заданий правительства.
    #[serde(default)]
    pub quest_counts: crate::gov_kinds::QuestCounts,
    /// Счёт кораблей звезды по видам: общий пересчёт — после Г6 и ещё раз в конце суток звезды;
    /// суммы созвездий и галактики — отдельно ([`AiWorld::sector_counts`]). Рождение доминатора прибавляет 1 сразу.
    #[serde(default)]
    pub ship_counts: [u32; 14],
    pub constellation: u32,
    /// В звезде идёт бой.
    pub battle: bool,
    /// Текущая сторона, прежняя сторона, серия доминаторов.
    pub control: [u8; 3],
    /// «Своя фракция» (скриптовая).
    pub faction: bool,
    /// Имя своей фракции: из сейва или записанное скриптом (`StarCustomFaction`).
    #[serde(default)]
    pub faction_name: String,
    pub dominion: u32,
    pub no_dominators: bool,
    /// Дни последнего присутствия доминаторов и пиратов — третий и четвёртый счётчики звезды.
    #[serde(default)]
    pub seen_days: [i32; 2],
    /// День последних наград за освобождение — пятый счётчик звезды.
    #[serde(default)]
    pub rewards_day: i32,
    /// Звезду только что взяли пираты или освободила коалиция: награды ждут конца её суток.
    #[serde(default)]
    pub rewards_pending: bool,
    /// Предметы в космосе (с ценой) и летящие (выброшенные; положение — точка назначения).
    pub items: Vec<AiItem>,
    pub flying: Vec<AiItem>,
}

/// Предмет в космосе для выбора ИИ: положение, вес, цена.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiItem {
    pub id: u32,
    pub kind: u8,
    pub x: f64,
    pub y: f64,
    pub size: i32,
    #[serde(deserialize_with = "crate::model::price_bits")]
    pub price: i32,
    pub count: i32,
}

/// Планета: флаги.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiPlanet {
    /// Рейнджеры с этой родной планетой.
    #[serde(default)]
    pub home_rangers: u16,
    pub flags: u8,
    pub main_pirate: bool,
    /// Номер текстового квеста планеты; нет — `None` (в сейве −1).
    #[serde(default)]
    pub text_quest: Option<u32>,
    pub faction: bool,
    /// Имя своей фракции планеты.
    #[serde(default)]
    pub faction_name: String,
    /// Состояние генератора планеты (рейды, набор групп).
    pub rng: u32,
    /// Отношения планеты к рейнджерам.
    pub relations: Vec<u8>,
    #[serde(default)]
    pub landed: bool,
}

/// Созвездие: звёзды и соседи.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Constellation {
    pub id: u32,
    /// Видно игроку: новости и события рынка.
    #[serde(default)]
    pub visible: bool,
    pub stars: Vec<u32>,
    pub neighbors: Vec<u32>,
    /// Контур отрезками и многоугольниками, запасной контур, связи звёзд — для
    /// карты галактики; миру не нужны. Координаты — единицы галактики.
    #[serde(default)]
    pub edges: Vec<[f32; 4]>,
    #[serde(default)]
    pub hidden_edges: Vec<[f32; 4]>,
    #[serde(default)]
    pub links: Vec<[f32; 4]>,
    #[serde(default)]
    pub polygons: Vec<Vec<[f32; 2]>>,
    #[serde(default)]
    pub hidden_polygons: Vec<Vec<[f32; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center: Option<[f32; 2]>,
}

/// Точка маршрута группы военных.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoutePoint {
    pub kind: u8,
    pub obj: u32,
    pub x: f64,
    pub y: f64,
    pub wait_mode: u8,
    pub wait_day: i32,
}

/// Группа военной операции.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub day: u32,
    pub seed: u32,
    pub rng: u32,
    pub ships: Vec<u32>,
    pub route: Vec<RoutePoint>,
}

/// Причина конца игры «чит-код `WIN`»: без экрана конца — «Об авторах», затем рекорды.
pub const CHEAT_WIN: i32 = 1000;

/// Конец игры: причина, день и свой конец скрипта. Причина 0 — `CustomWin` / `CustomLose`,
/// 4 — ответ `exit_end` («обращение в Террон»), 5 и выше — `EndGame(n)` (финалы сюжета). Гибель игрока сюда не
/// пишется.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameEnd {
    pub reason: i32,
    pub day: i32,
    pub custom: Option<CustomEnd>,
}

/// Свой конец скрипта `CustomWin` / `CustomLose`: победа ли, текст (первый аргумент) и
/// имя своей картинки (второй; элемент формы `CustomEnd<имя>`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomEnd {
    pub win: bool,
    pub text: String,
    pub pic: String,
}

/// Событие галактики.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GalaxyEvent {
    pub kind: String,
    pub day: i32,
    pub data: Vec<i32>,
    /// Текстовые данные (`list32<wstr>`): имя и особый ключ вида у `PlayerAcceptsMoneyForTruce` и подобных.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<String>,
}

/// Кто сдал задание: событие галактики `PlayerFinishesQuest` игрока не называет.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QuestDone {
    pub day: i32,
    /// Числа события.
    pub data: Vec<i32>,
    pub ship: u32,
}

/// Галактика: созвездия, группы, боссы, сложность, правила партии.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AiWorld {
    /// Товары складов, которые скрипт смотрит как предметы: копии записей [`crate::model::StoredGoods`] с их номером.
    #[serde(skip)]
    pub stored_goods_items: std::collections::BTreeMap<u32, crate::model::GearItem>,
    /// Ссылки FindItemInStorage на подарки с чужого личного склада. Тройка — скрипт, хозяин и предмет.
    /// Номера выдаём от i32::MAX вниз, отдельно от индексов видимого списка. При сортировке номер остаётся у вещи.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub storage_gifts: Vec<(usize, u32, u32)>,
    /// Кто сдал задания последних суток.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quests_done: Vec<QuestDone>,
    /// Починка корпуса флагманов узлами: корабль и прибавка прочности `р` — до плёнки его
    /// звезды, где она станет числом `−р` на флагмане в конце плёнки ([`crate::sim`]). В сейв не идёт.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flag_repairs: Vec<(u32, i32)>,
    /// Чит лонгплея: корабли, которым урон в бою не опускает корпус ниже 1.
    /// В сейв не идёт.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub cheat_god: std::collections::BTreeSet<u32>,
    /// Оклики ИИ, ждущие ответа игроков.
    #[serde(default)]
    pub hails: Vec<crate::hail::Hail>,
    /// Предметы, выброшенные до шагов суток звезды или вне их: кораблями, в разговоре,
    /// скриптом с целью. Здесь — вид с точкой выброса, точка назначения — в
    /// «летящих» звезды; шаги её суток ставят предмет в звезду и ведут до цели.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub script_landing: std::collections::BTreeMap<u32, Vec<crate::look::SpaceItem>>,
    /// Последний номер суток, с которым прошли сутки здоровья корабля игрока: один
    /// проход за номер — при подготовке или, если её не было, в сутках звезды игрока.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub health_done: std::collections::BTreeMap<u32, u32>,
    /// Вид последнего разговора, который начал корабль: ставит ответ на оклик
    /// игрока скриптов, не сбрасывается.
    #[serde(default)]
    pub last_talk_type: i32,
    /// Заказы боя аркады скриптами и сборка их кораблей.
    #[serde(default)]
    pub ab: crate::arcade::AbState,
    /// Конец игры: после него у всех игроков экран конца.
    #[serde(default)]
    pub game_end: Option<GameEnd>,
    /// Выдающиеся рейнджеры — id кораблей: торговец, пират, воин.
    #[serde(default)]
    pub outstanding: [u32; 3],
    pub seed: i32,
    pub rng: u32,
    /// Состояние генератора для файла записи, которая сама создала станции-двойники игроков
    /// ([`World::prepare_bridges`](crate::World::prepare_bridges)); в прочих записях нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_rng: Option<u32>,
    /// Блазер, Келлер, Террон.
    pub bosses: [u32; 3],
    pub keller_star: u32,
    /// Звезда, куда при создании галактики поставлен Террон: её переход к пиратам или коалиции —
    /// `PIECECREATOR`.
    #[serde(default)]
    pub piece_star: u32,
    /// Состояние миссии Келлера, квоты появления рейнджеров, исследования доминаторов, ходы боссов и итогов, день
    /// следующего спецкорабля.
    pub keller_state: i32,
    /// Квоты флагманов по расе пилота `Кв[0…4]`: пересчёт — сутки галактики
    /// (`wb_fly.rs`), расход — покупка флагмана планетой (`birth.rs`).
    pub ranger_quotas: [i32; 5],
    pub research: [(f64, u32); 3],
    pub boss_turns: Vec<i64>,
    pub next_special_day: i32,
    pub events: Vec<GalaxyEvent>,
    /// Переопределения интерфейса скриптов `InterfaceState`: форма, путь,
    /// состояние. Один на партию; клиенты накладывают его на свои экраны (протокол 137, `mv_proto::UiOverrides`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_state: Vec<(String, String, i32)>,
    /// Исходные значения в записях импортированного .sav до применения скриптов.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_ui: Option<crate::uiform::OriginalUi>,
    /// Личные изменения поверх общих списков.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub player_ui: std::collections::BTreeMap<crate::PlayerId, crate::uiform::PlayerUi>,
    /// Переопределения положения элементов `InterfacePos`: форма, путь,
    /// сдвиг `x, y, z` от исходных точки и глубины. Один на партию; клиенты накладывают его на свои экраны (протокол 137).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_pos: Vec<(String, String, [i32; 3])>,
    /// Тексты штатных форм из InterfaceText.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_text: Vec<(String, String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_image: Vec<(String, String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_size: Vec<(String, String, [i32; 2])>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub place_overrides: Vec<(String, usize, i32, f32)>,
    #[serde(default)]
    pub sys_rng: u32,
    /// Отложенные предметы галактики: имя и предмет.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vault: Vec<(String, crate::model::GearItem)>,
    /// Свои орудия модов — описания по номеру записи.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_weapons: Vec<crate::custom_weapons::CustomWeapon>,
    /// Полные записи предметов снаряжения, лежащих в космосе (по номеру предмета): выпавших при гибели, выброшенных,
    /// сброшенных. Подбор захватом возвращает их в трюм целиком; нет записи — предмет собирается из полей предмета
    /// звезды (`hook.rs`).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub space_gear: std::collections::BTreeMap<u32, crate::model::GearItem>,
    /// Виды новостей галактики по порядку списка.
    #[serde(default)]
    pub news: Vec<u8>,
    /// Дни тех же записей.
    #[serde(default)]
    pub news_days: Vec<u32>,
    /// Номера и тексты тех же записей и последний
    /// выданный номер.
    #[serde(default)]
    pub news_ids: Vec<u32>,
    #[serde(default)]
    pub news_texts: Vec<String>,
    #[serde(default)]
    pub next_news_id: u32,
    #[serde(default)]
    pub process_rng: u32,
    /// Признак «добить» Келлера: один на процесс, не в сейве; ставит `KellerKill()`,
    /// читает бой с Келлером после разговора.
    #[serde(default, skip)]
    pub keller_kill: bool,
    /// Состояние скриптов из сейва: общие переменные, шаблоны, запущенные скрипты целиком; исполняются в сутках при [`AiWorld::scripts_on`] (`crate::scripts`).
    #[serde(default)]
    pub scripts: mv_script::state::ScriptsState,
    /// Исполнять скрипты в сутках (`scripts.rs`); по умолчанию выключено — мир без исходников скриптов прежний.
    #[serde(default)]
    pub scripts_on: bool,
    /// Пиратов из рас, пиратов клана, транспортов галактики: из слепка, растут при
    /// порождении (`crate::birth`), уменьшаются гибелью и сменой клана.
    #[serde(default)]
    pub pirate_counts: [u32; 3],
    pub difficulty: [u8; 8],
    pub war: [i32; 3],
    /// Поля защиты корня сейва.
    #[serde(default)]
    pub protection: Protection,
    /// Число загрузок партии: новая игра — 0, каждая загрузка сейва — +1; сохранение не меняет.
    #[serde(default)]
    pub loads: u32,
    /// Свои правила партии; пусто — правил нет.
    pub rules: Vec<u8>,
    pub constellations: Vec<Constellation>,
    pub groups: Vec<Group>,
    /// Рейнджеры галактики: порядок задаёт индекс в списках отношений.
    pub ranger_ids: Vec<u32>,
    /// Последнее распределение мест для фраз кораблей.
    #[serde(default)]
    pub rating_order: Vec<u32>,
    /// Средняя и наибольшая сила рейнджеров.
    pub avg_strength: f64,
    pub max_strength: f64,
    /// Уровень корпуса сильнейшего рейнджера при последнем пересчёте силы галактики.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strongest_hull_level: Option<i32>,
    /// Богатейший и сильнейший рейнджеры последнего пересчёта: ушёл из списка — пересчёт сразу.
    #[serde(default)]
    pub richest: u32,
    #[serde(default)]
    pub strongest: u32,
    /// Средний капитал рейнджеров.
    #[serde(default)]
    pub avg_capital: i32,
    /// Закрепление UtilityFunctions. В сейве игры отсутствует.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_capital: Option<i32>,
    /// Последнее переданное `SetRangersCapital` число (≥ 0): его закрепляет режим 1 без числа.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub pinned_capital: i32,
    /// Общий для скриптов результат последнего поиска.
    #[serde(skip)]
    pub nearby_ships: Vec<u32>,
    #[serde(skip)]
    pub(crate) auto_search: std::collections::BTreeMap<u32, crate::scripts::Search>,
    /// Только на время боя звезды с UtilityFunctions. После боя узлы возвращаются плану.
    #[serde(skip)]
    pub script_paths: std::collections::BTreeMap<u32, Vec<crate::path::Node>>,
    /// Наибольший капитал рейнджера.
    #[serde(default)]
    pub max_capital: i32,
    /// Корабли скриптов: привязки «корабль → скрипт, группа, номер состояния» из слепка; меняют их
    /// `ShipJoin`, смена состояния, конец скрипта и гибель.
    #[serde(default)]
    pub script_ships: Vec<ScriptShip>,
    #[serde(skip)]
    pub free_flight: Vec<u32>,
    /// Решать в сутках звезды только эти корабли (сутки ИИ по `ShipFreeFlight`); `None` — все.
    #[serde(skip)]
    pub decide_only: Option<Vec<u32>>,
    #[serde(skip)]
    pub no_prepare: bool,
    /// Идёт предпрогон новой игры: подготовки звезды игрока нет, а первые сутки галактики и первые
    /// сутки его звезды — урезанные. Ставит [`crate::World::prerun_day`].
    #[serde(skip)]
    pub prerun: bool,
    /// Корабли, назначившие цели орудий в своём решении: проход после решений звезды их
    /// пропускает. Рабочее поле суток.
    #[serde(skip)]
    pub aimed: std::collections::BTreeSet<u32>,
    /// Корабли, чьи сутки идут заново после перемирия: между сутками —
    /// сразу (`crate::World::flush_reruns`), в решениях звезды — в их конце.
    #[serde(skip)]
    pub rerun: Vec<u32>,
    /// Предметы вне кораблей из кода скриптов (`CreateEquipment`, `GetItemFromShip`; `scripts::gear`) по id — до
    /// `AddItemToShip` или `FreeItem`.
    #[serde(default)]
    pub script_items: std::collections::BTreeMap<u32, crate::model::GearItem>,
    /// Тексты `Lang.dat` (`Script.*`, `FormRuins.*`) для `CT` скриптов и разговоров станций: путь → строка. Мир их не
    /// читает сам — их кладёт загрузчик ([`crate::World::attach_texts`]); в слепок не пишутся.
    #[serde(skip)]
    pub texts: std::sync::Arc<std::collections::BTreeMap<String, String>>,
    /// Вид эффекта прыжка игрока.
    #[serde(default)]
    pub jump_effect: u8,
    /// Режимы-читы партии: уровень доминаторов 0…3, бессмертная техника, патроны,
    /// бог, сверхсканер, стазис. Включаются только чит-кодами; «особого режима игры» в сейве нет — всегда выключен.
    #[serde(default)]
    pub cheat_modes: [u8; 6],
    /// Кто остановил время. В старых сохранениях источник неизвестен.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by_autobot: Option<bool>,
    /// «Железная воля» партии.
    #[serde(default)]
    pub iron_will: bool,
    /// Глобальные запуски игроков за сутки: корабль, звезда, вход.
    #[serde(skip)]
    pub global_runs: Vec<(u32, u32, i32)>,
    /// Игрок ушёл в прыжок в своей звезде в эти сутки (ставит ход суток до дел галактики).
    #[serde(default)]
    pub player_jumped: bool,
    /// Счётчики номеров кораблей и предметов из сейва и порядок общего списка планет
    /// галактики (поле 20); пусто — нет в слепке.
    #[serde(default)]
    pub next_ship_id: u32,
    #[serde(default)]
    pub next_item_id: u32,
    /// Номер первой планеты скрипта в партии без загрузок: «последняя + 2».
    #[serde(default)]
    pub next_planet_id: u32,
    #[serde(default)]
    pub planet_order: Vec<u32>,
    #[serde(default)]
    pub star_order: Vec<u32>,
    /// Счётчик номеров снарядов: в сейве его нет — при загрузке наибольший номер снаряда + 1.
    #[serde(default)]
    pub next_missile: u32,
    /// Последняя ссылка на особые сведения корабля: ссылки больше 10 000.
    #[serde(default)]
    pub last_info: u32,
    /// Звёзды под защитой идущих скриптов: признак «защищать» звезды в файле скрипта `.scr`,
    /// звёзды скрипта сейва — по имени; слепок кладёт готовый список (`galaxy.script_protected`).
    #[serde(default)]
    pub script_protected: Vec<u32>,
    /// Суммы счёта кораблей по видам у созвездий и у галактики — с последнего общего пересчёта: в
    /// Г6 они вчерашние. Пусто — старое сохранение, до первого пересчёта берутся счёты звёзд.
    #[serde(default)]
    pub sector_counts: BTreeMap<u32, [u32; 14]>,
    /// Ярусы удалённости созвездий 0…3: считаются при создании партии и при каждой загрузке
    /// ([`World::recount_sector_tiers`](crate::World::recount_sector_tiers)), в сейв не пишутся; нет созвездия — 3.
    #[serde(skip)]
    pub sector_tiers: BTreeMap<u32, usize>,
    #[serde(default)]
    pub galaxy_counts: Option<[u32; 14]>,
    /// Следующий номер чёрной дыры: в сейв не пишется, после загрузки — наибольший номер
    /// дыры + 1 (1, если дыр нет).
    #[serde(default)]
    pub next_hole: u32,
}

/// Привязка корабля к скрипту: файл скрипта (`Script.MS_Begin`), группа, id корабля, номер состояния (−1 — нет).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptShip {
    pub script: String,
    pub group: i32,
    pub ship: u32,
    pub state: i32,
}

/// Поля защиты корня сейва: движок их не ставит — берёт из сейва и хранит; новая партия — нули.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Protection {
    /// Признаки защиты: «правка обнаружена» (п. 8) и второй (п. 9).
    #[serde(default)]
    pub flags: [bool; 2],
    /// Очки читов (п. 11).
    #[serde(default)]
    pub cheat_points: i32,
    /// Значения защиты (п. 52): третье — код ошибки целостности.
    #[serde(default)]
    pub values: [i32; 4],
    /// «Тонкая настройка применена» (п. 64).
    #[serde(default)]
    pub fine_tune: bool,
    /// Имя из дампа правок (п. 65), закодированное как в сейве: настоящее — 1-й, 3-й, 5-й… знаки.
    #[serde(default)]
    pub dump_name: String,
}

impl AiWorld {
    /// Добавить новость вида `kind` с днём `day` в конец списка.
    /// Добавить новость: пустой текст или текст, который уже есть в списке (любого вида), — ничего
    /// (`false`); иначе номер — счётчик + 1, запись в конец. Текст по ключу — `crate::World::galaxy_news`.
    pub fn add_news(&mut self, kind: u8, day: u32, text: String) -> bool {
        if text.is_empty() || self.news_texts.contains(&text) {
            return false;
        }
        self.news.push(kind);
        self.news_days.push(day);
        self.next_news_id = self.next_news_id.wrapping_add(1);
        self.news_ids.push(self.next_news_id);
        self.news_texts.push(text);
        true
    }

    /// Удалить новости старше 30 суток: с днём меньше `day − 30`.
    pub fn drop_old_news(&mut self, day: u32) {
        // Журнал событий: старше 1 825 суток — нет, и не больше 10 000.
        let day_i = i64::from(day);
        self.events.retain(|e| day_i - i64::from(e.day) <= 1825);
        let extra = self.events.len().saturating_sub(10_000);
        self.events.drain(..extra);
        let limit = i64::from(day) - 30;
        let mut i = 0;
        while i < self.news.len() {
            if self.news_days.get(i).is_some_and(|&d| i64::from(d) < limit) {
                self.news.remove(i);
                self.news_days.remove(i);
                if i < self.news_ids.len() {
                    self.news_ids.remove(i);
                }
                if i < self.news_texts.len() {
                    self.news_texts.remove(i);
                }
            } else {
                i += 1;
            }
        }
    }

    /// Правило «случайность» включено: ИИ берёт общий генератор,
    /// воспроизводить нечего.
    pub fn rules_on(&self) -> bool {
        self.rules.first().is_some_and(|b| *b != 0) && self.rules.get(20).is_some_and(|b| *b != 0)
    }
}

/// Для `skip_serializing_if`: ноль.
fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

pub(crate) fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

/// Для `skip_serializing_if`: точки нет.
fn no_point(v: &(f64, f64)) -> bool {
    *v == (0.0, 0.0)
}

/// Для `skip_serializing_if`: пара нулей.
pub(crate) fn is_zero_pair(v: &(u32, u32)) -> bool {
    *v == (0, 0)
}
