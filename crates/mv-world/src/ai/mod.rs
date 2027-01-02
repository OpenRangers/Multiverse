pub mod afterburner;
pub mod buy;
pub mod dominator;
pub mod enemy;
pub mod extort;
pub mod fear;
pub(crate) mod flag_home;
pub mod forces;
pub mod galaxy;

pub mod help;

pub mod items;
pub mod keller;
pub mod military;
mod opening_batch;
pub mod overload;
pub use opening_batch::StarStats;
pub mod pirate;
#[path = "../player_droid.rs"]
mod player_droid;
pub(crate) use player_droid::droid_wear;
use player_droid::{apply_droid_wear, artifact_heal, blocks_droid, droid_repair};

pub mod power;
pub mod progress;
pub mod queue;
pub mod ranger;

pub mod relation;
pub mod rng;

pub mod shop;
pub(crate) mod shop_week;
pub mod station_shop;
pub mod stay;
pub mod trade;
pub mod trader;
pub mod tree;
pub mod view;

use crate::model::*;
use crate::sim::Brain;
use queue::Goal;
use rng::ShipRng;
use view::*;

/// Итог ветви дерева: оставить прежний приказ, снять его или выдать новый.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Keep,
    Clear,
    Set(Goal),
}

/// Побочные изменения корабля, которые решение просит записать в мир.
#[derive(Clone, Debug, Default)]
pub struct Patch {
    /// Только общая часть. Состояние приказа принадлежит скрипту.
    pub(crate) script_only: bool,
    /// Сутки скрипта корабля идут сразу за решением ([`AiBrain::scripted_turn`]): срок тюрьмы — после них.
    pub(crate) script_turn: bool,
    /// Код состояния снял привязку к скрипту — решения вида в те же сутки: общая часть уже прошла,
    /// «бой рядом» тоже.
    pub(crate) released: bool,
    /// Сколько раз сутки повторились внутри этого хода ([`day_again`]).
    pub(crate) repeats: u32,
    /// «Последний обработанный день» := сутки решения — после общей части суток.
    pub last_day: Option<i32>,
    /// Повтор суток в тот же день: суточной части нет.
    pub(crate) rerun: bool,
    /// Предпочитаемая карьера рейнджерши в начале её суток.
    pub(crate) preference: Option<u8>,
    /// «Снять» и «надеть» раскладок этих суток по порядку.
    pub(crate) wear_log: buy::WearLog,
    /// «Дни без игрока» +1 в общей части суток: воин вышел из гарнизона сегодня и прибавку начала суток пропустил.
    pub unseen_bump: bool,
    /// «Знание техники» в первые сутки корабля (0 → 3).
    pub tech_knowledge: Option<u8>,
    /// Записи здоровья капитана NPC после суток: прогресс и дни.
    pub(crate) health: Option<(Vec<f64>, crate::health::Health)>,
    pub to_destroy: bool,
    pub days_docked: Option<i32>,
    /// «Последняя планета посадки» в общей части суток (пират на пиратской планете).
    pub last_planet: Option<u32>,
    pub planet_queue: Option<Vec<queue::Entry>>,
    pub hull_hp: Option<i32>,
    pub effects: Option<Vec<crate::effects::Effect>>,
    /// Прибавка прочности ремонтным дроидом (входит в `hull_hp`): мир шлёт по ней событие 14 `OnDroidRepair` и правит `hull_hp` по итогу.
    pub droid_add: Option<i32>,
    /// Сколько топлива вытекло из сломанного бака — до заправки.
    pub(crate) leak: u32,
    /// Цели орудий, назначенные в решении ([`aim`]); `None` — прежние остаются.
    pub(crate) aims: Option<crate::targets::Aims>,
    /// Корабль назначал цели в решении: проход после решений звезды его пропускает.
    pub(crate) aimed: bool,
    /// Номер дроида и потеря состояния при ремонте.
    pub(crate) droid_wear: Option<(u32, f64)>,
    pub prison: Option<u32>,
    /// Задержание рейнджера или пирата на этой планете: «победы в системе» над пиратами и
    /// «обычными» := 0 у него самого, прощение врага, отношения и новость вида 40 — в мире ([`World::npc_arrested`]).
    pub arrest: Option<PlanetId>,
    /// Положение, пересчитанное в сутки задержания и освобождения.
    pub standing: Option<u8>,
    pub enemy: Option<u32>,
    pub group_step: Option<u16>,
    pub pressure: Option<f64>,
    pub in_fear: Option<bool>,
    /// Итог первого пересчёта страха за сутки у рейнджера в космосе, из общей части: по нему — очередь планет. `None` — решение вне суток корабля.
    pub(crate) first_fear: Option<bool>,
    /// Страх последнего пересчёта перед выкупом преследователю: враг и давление набега этого же
    /// пересчёта уже в корабле, дерево вида берёт его, а не считает заново.
    pub(crate) fear_done: Option<bool>,
    /// Сглаженные скорости после общей части суток: своя и врагов.
    pub smooth_speeds: Option<(i32, i32)>,
    /// Скорость дня пересчитана событием суток (починка на месте): с текущим грузом и выходом двигателя после суточной
    /// прибавки.
    pub speed_recalc: bool,
    /// Показатели корабля, со скоростью вместе, пересчитаны в космосе посреди суток: перемирие у
    /// следовавшего, починка флагмана узлами и его манёвр с усилением.
    pub refresh: bool,
    /// Итог вызова включения форсажа; `None` — сегодня не вызывался.
    pub afterburner: Option<bool>,
    /// Новый приказ выдан «абсолютным».
    pub absolute: bool,
    /// Корабль на планете или у станции заправился до полного бака.
    pub refuel: bool,
    /// Там же пополнены ракеты и торпеды — до полного, бесплатно.
    pub(crate) rearm: bool,
    /// То же вдали от игрока, раз в 50 суток в любом месте, — только у надетых орудий ([`stay::rearm_due`]).
    pub(crate) rearm_worn: bool,
    /// Корабль выходит из группы военной операции (бой в звезде).
    pub leave_group: bool,
    /// Список «что подобрать» после занесения предметов в радиусе крюка.
    pub pickups: Option<Vec<u32>>,
    /// Сделки с товарами на планете.
    pub trade: Option<trade::Trade>,
    /// Наборы предложений планеты кораблю по порядку вызовов покупки: тяги генераторов
    /// планеты и галактики.
    pub offers: Vec<shop::OfferSet>,
    /// Покупка снаряжения торговцем: снаряжение, деньги, гладкие показатели, номера предметов.
    pub bought: Option<buy::Bought>,
    /// Снаряжение после раскладки «надеть лучшее» в общей части суток в космосе.
    pub arranged: Option<Vec<GearItem>>,
    /// Артефакты после раскладки или оптимизации.
    pub artifacts: Option<Vec<GearItem>>,
    /// Суточный износ надетых артефактов в космосе: общее правило идёт при записи итога.
    pub(crate) artifact_wear: Option<f64>,
    /// Износ двигателя тяжёлого корабля ([`heavy_engine`]).
    pub(crate) engine_wear: Option<f64>,
    /// Доход лайнера и дипломата после покупки.
    pub income: u32,
    /// Вымогательство: попытки этого хода, перемирие и деньги вымогателя.
    pub extortions: Vec<extort::Extortion>,
    /// Выкуп за мир врагу-NPC: кому, сумма, согласился ли, его пересчёт страха — по
    /// порядку.
    pub ransom: Vec<(ShipId, u32, bool, Option<fear::Recount>)>,
    pub truce: Option<u32>,
    pub money: Option<u32>,
    /// «Бой рядом»: новые значения своей записи отношений (номер рейнджера,
    /// отношение) и сдвиги записи родной планеты военного (номер рейнджера, Δ с обаянием).
    pub relations: Vec<(usize, u8)>,
    pub home_rel: Vec<(usize, i32)>,
    /// «Бой рядом» опустил отношение рейнджера к его лидеру до `≤ 30` — проверка ухода напарника: `World::partner_leave_check` при записи патча.
    pub partner_check: bool,
    pub partner_leave: Option<(ShipId, u32)>,
    /// Согласившиеся на просьбу о помощи этого хода: им — враг и следование «абсолютно».
    pub helpers: Vec<help::Helper>,
    /// Корабль игрока под `ShipFreeFlight`: союзник согласился помочь — «атака с преследованием» этой цели
    /// ([`help::hero_joins`]).
    pub(crate) pursuit: Option<ShipId>,
    /// Товарищи по группе на точке ожидания, которым записан враг ходящего.
    pub alerted: Vec<help::Helper>,
    /// Обиды целей просьб о помощи этого рейнджера: цель (по разу за каждого спрошенного) и
    /// учтена ли обида уже в слое решений звезды.
    pub(crate) slights: Vec<(ShipId, bool)>,
    /// Переговоры с NPC, которые услышат игроки рядом: просьба о помощи, вербовка.
    pub(crate) chats: Vec<crate::hail::Chat>,
    /// Вербовка напарника рейнджером: кандидат, сумма от вербующего, дни контракта.
    pub recruits: Vec<(ShipId, u32, u32)>,
    /// Груз сброшен в страхе перед этим кораблём: эфир игрокам рядом.
    pub fear_of: Option<ShipId>,
    /// Оклики игроков этого хода (`hail.rs`): тяги взяты, ответ — со следующего дня.
    pub hails: Vec<crate::hail::Hail>,
    /// Раскрытия серий маскировки игроков проверкой доминатора.
    pub reveals: Vec<crate::cloak::Reveal>,
    /// Миссия Келлера: новое состояние и звезда цели.
    pub keller: Option<(i32, StarId)>,
    /// Звезда атаки или похода к исследованию, запущенных Келлером в этот ход, — для пузыря анализатора.
    pub keller_attack: Option<StarId>,
    /// Босс: ремонт и заправка — после общей части его суток ([`dominator::service`]).
    pub(crate) serviced: bool,
    /// Вторжения, посчитанные боссом в этот ход.
    pub(crate) invasion: Option<galaxy::Invasion>,
    /// Эскорт Бертора: по одному элементу на Клига — его зерно (тянется из генератора
    /// галактики в решении звезды), и состояние генератора галактики после зерен.
    pub escort: Vec<u32>,
    pub escort_galaxy: Option<u32>,
    /// Ветвь дерева, которой кончился день.
    pub tag: &'static str,
    /// Прибавки активности карьер этого хода: торговец, пират, воин.
    pub activity: [u8; 3],
    /// Разбор активности рейнджера в повторе суток.
    pub(crate) careers: Option<Careers>,
    /// Обычные изменения отношения планет к кораблю: штраф незаконной сделки рейнджера.
    pub planet_relations: Vec<(PlanetId, i32)>,
    /// Узлы флагмана военных: починка и усиление.
    pub flag_nodes: Option<military::FlagNodes>,
    /// Сданная протоплазма и тренировка навыков на посадке.
    pub nodes_in: Option<buy::NodesIn>,
    /// Сброс при перегрузе в космосе (`overload`): корабль после него и выброшенное.
    pub overload: Option<overload::Overload>,
    /// Повышение рейнджера на военной базе: звание и очки — до прогресса.
    pub(crate) rank: Option<(u8, u32)>,
    /// «Невидимый прогресс».
    pub progress: Option<progress::Progress>,
}

/// Итог разбора активности рейнджера в повторе его суток: корабль после него и карьеры, в которых
/// он стал выдающимся.
#[derive(Clone, Debug, Default)]
pub(crate) struct Careers {
    career: [u8; 3],
    advance: [u8; 3],
    exp: [i64; 2],
    became: Vec<(usize, i64)>,
    /// Разобранная активность.
    spent: [u8; 3],
    /// Разбор в повторе суток — после «невидимого прогресса» и дел первого хода, а не до них.
    late: bool,
}

impl Careers {
    fn apply(&self, s: &mut Ship) {
        (s.ai.career, s.ai.advance) = (self.career, self.advance);
        for (a, n) in s.ai.activity.iter_mut().zip(self.spent) {
            *a = if self.late { 0 } else { a.saturating_sub(n) };
        }
        [s.ai.exp, s.ai.free_exp] = self.exp;
    }
}

impl Patch {
    /// До записи решения в слой один корабль может несколько раз получить или выбросить вещи.
    pub(crate) fn next_item_id(&self, v: &View) -> u32 {
        let mut next = v.next_item_id();
        if let Some(b) = &self.bought {
            next = next.max(b.next_item_id);
        }
        if let Some(o) = &self.overload {
            next = next.max(o.next_id);
        }
        if let Some(p) = &self.progress {
            next = next.max(p.next_item_id);
        }
        for item in self.extortions.iter().filter_map(|x| x.items.last()) {
            next = next.max(item.id.wrapping_add(1));
        }
        next
    }
}

/// Что решение дня сделало с одним кораблём.
#[derive(Clone, Debug)]
pub struct Decision {
    pub ship: ShipId,
    /// Выданный приказ; `None` — прежний оставлен.
    pub order: Option<Order>,
    /// Приказ был при начале дня.
    pub had_order: bool,
    /// Ветвь дерева, которой кончился день.
    pub tag: &'static str,
}

/// Вызов выбора серии корпуса в наборе предложений кораблю.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeriesLog {
    pub star: StarId,
    pub planet: PlanetId,
    pub ship: ShipId,
    pub call: shop::SeriesCall,
}

/// Первый набор транспорта за день: корабль, первый номер предмета, предложения (вид, уровень, размер, владелец).
pub type BuySet = (ShipId, u32, Vec<(u8, i32, i32, u8)>);

#[derive(Default)]
pub struct AiBrain {
    /// Решения кораблей звёзд, принятые в течение дня (без подготовки звёзд игроков на следующий день).
    pub log: Vec<Decision>,
    /// Приказы от галактики выключены: гарнизоны, группы, рейды, вторжения.
    pub no_galaxy: bool,
    /// Что галактика сделала в начале и в конце последнего дня.
    pub galaxy: galaxy::GalaxyLog,
    /// Выборы серии корпуса в наборах предложений кораблям за день (по порядку вызова).
    pub series_log: Vec<SeriesLog>,
    /// Наборов предложений кораблям за день.
    pub offer_sets: usize,
    /// Попытки вымогательства за день, по порядку ходов.
    pub extortions: Vec<extort::Extortion>,
    /// Наборы предложений выключены.
    pub no_shop: bool,
    /// Технологический уровень галактики на начало суток.
    tech: i32,
    pub buy_bind: std::collections::BTreeMap<(ShipId, u32), u32>,
    /// Первые наборы транспортов за день: корабль, первый номер, предложения (вид
    /// предмета, уровень, размер, владелец).
    pub buy_sets: Vec<BuySet>,
    /// Номер дня, который считает вызов (решения следующего дня в журнал не пишутся).
    day0: Option<u32>,
    /// Только до входа в соответствующую звезду. В мир и сохранение не попадает.
    pending: std::collections::BTreeMap<StarId, opening_batch::Plan>,
    pub star_stats: StarStats,
    pub audit: Option<crate::StarAudit>,
    /// Идут решения корабля, которого код состояния отпустил в эти же сутки ([`Patch::released`]).
    released: bool,
    /// Идут сутки заново вместе с сутками скриптов ([`AiBrain::repeat_days`]).
    repeat: bool,
    /// Корабли скриптов, чьи сутки повторились внутри их хода ([`day_again`]), — по разу на повтор.
    repeated: Vec<ShipId>,
}

/// Проход решений кораблей звезды с конца её списка. Сутки скрипта — в сутках самого корабля, до следующих кораблей, поэтому корабль под скриптом — отдельный отрезок прохода.
struct Pass {
    star: StarId,
    /// Станции ходят в этом же проходе.
    ordered: bool,
    only: Option<Vec<ShipId>>,
    ready: Option<opening_batch::Plan>,
    /// Последний отрезок, отрезок корабля под скриптом.
    last: bool,
    scripted: bool,
    handled: std::collections::BTreeSet<ShipId>,
    orders: Vec<(ShipId, Order)>,
    leaving: Vec<ShipId>,
}

impl Pass {
    /// Приказы и выходы из групп решивших — в мир: их увидят код скрипта и следующие корабли.
    fn flush(&mut self, world: &mut World) {
        self.leave_groups(world);
        for (id, order) in self.orders.drain(..) {
            world.give_order(id, order);
        }
    }

    fn leave_groups(&mut self, world: &mut World) {
        let gone = std::mem::take(&mut self.leaving);
        if !gone.is_empty() {
            for g in &mut world.ai.groups {
                g.ships.retain(|s| !gone.contains(s));
            }
        }
    }
}

impl AiBrain {
    pub fn new() -> AiBrain {
        AiBrain::default()
    }

    /// Решения всех звёзд сразу по состоянию мира сейчас (для проверок): дела галактики, потом корабли каждой звезды.
    pub fn decide(&mut self, world: &mut World) -> Vec<(ShipId, Order)> {
        self.begin_day(world);
        self.galaxy_start(world);
        let mut out = Vec::new();
        let stars: Vec<StarId> = world.stars.keys().copied().collect();
        for sid in stars {
            out.extend(self.decide_star(world, sid));
        }
        out
    }
}

/// Корабль, который решает ИИ: NPC в списке звезды, не станция, не игрок, не под абсолютным приказом скрипта. Рейнджер
/// под абсолютным приказом скрипта сутки проходит (общая часть: последний день, тяги, сглаживание), приказ остаётся
/// ([`ranger::Scripted::Hold`]): в сейвах обеих партий 15 из 15 (`r007tape_A` 341: рейнджерша 1311 «Мира»).
pub fn is_ai_ship(s: &Ship) -> bool {
    has_common_day(s) && (s.ai.script_absolute == 0 || s.look.label == LABEL_RANGER)
}

/// Скрипт заменяет дерево решений, а общая часть остаётся.
fn has_common_day(s: &Ship) -> bool {
    !(s.human || s.player.is_some() || s.is_fixed() || s.hyper || matches!(s.look.label, 5 | 255))
}

/// Дрон, чьи сутки идут: в гипере своих решений у него нет.
fn open_drone(s: &Ship) -> bool {
    s.ai.drone.is_some() && !s.hyper
}

/// Корабль, у которого за сутки пересчитывается страх: NPC четырёх обычных видов.
fn has_fear(s: &Ship) -> bool {
    !s.human
        && s.player.is_none()
        && matches!(
            s.look.label,
            LABEL_RANGER | LABEL_PIRATE | LABEL_TRANSPORT | LABEL_MILITARY
        )
}

/// Лечение дроидом корабля в гипере: новая прочность корпуса и износ дроида (номер, величина).
type HyperDroid = (i32, Option<(u32, f64)>);

/// Решение дня для одного корабля.
struct Outcome {
    act: Act,
    rng: u32,
    patch: Patch,
}

fn first_draws(v: &View, s: &Ship, rng: &mut ShipRng, repaired: bool, rerun: bool) -> (u32, f64) {
    if rerun {
        return (0, 0.0);
    }
    if repaired {
        // Две тяги (сработал, износ дроида); у доминаторов дроид не изнашивается — одна.
        let _ = rng.unit();
        if s.look.label != LABEL_DOMINATOR {
            let _ = rng.unit();
        }
    }
    let loss = leak(v, s, rng);
    (loss, rng.real(0.1, 0.3))
}

fn heavy_engine(v: &View, s: &Ship, rng: &mut ShipRng) -> Option<f64> {
    let wear = &v.w.rules.balance.attrition;
    if s.order.kind == OrderKind::None
        || !matches!(s.look.label, LABEL_RANGER | LABEL_TRANSPORT | LABEL_PIRATE)
    {
        return None;
    }
    let mass = v.w.ship_mass(s);
    if mass <= wear.mass_min {
        return None;
    }
    let k = crate::econ::remap(mass, wear.mass_min, wear.mass_max, 0.0, wear.large - 1.0);
    Some(rng.unit() * wear.engine * k * 0.5)
}

/// Утечка сломанного бака: одна тяга `U`. Артефакт топлива (11) не даёт баку течь.
fn leak(v: &View, s: &Ship, rng: &mut ShipRng) -> u32 {
    if v.w.tank_leaks(s) {
        crate::gal_events::leaked(&v.w.rules.balance.attrition, rng.unit())
    } else {
        0
    }
}

/// «Бой рядом»: кандидаты и тяги `U` проверки.
fn near_draws(v: &View, s: &Ship, rng: &mut ShipRng) -> Vec<(ShipId, i32)> {
    // «Преследующий рейнджер» — часть суток обычных кораблей (рейнджер, пират, торговец, военный); у доминаторов всех
    // видов, с боссами и Бертором, её нет. «Бой рядом»: рейнджер `р`
    // (игрок тоже) гонится за своим врагом `Ц`; `К` «отлично» к `Ц` — у NPC `р` тяга `U` (≤ 0,1 — проверка), у игрока
    // проверка сразу: `Ц` не целит `р` и «враждебно» к нему — `−2`; `К` «враждебно» к `Ц`, а `Ц` к `р` тоже — `+2`.
    let mut near = Vec::new();
    if s.look.label == LABEL_DOMINATOR || s.owner == OWNER_DOMINATORS {
        return near;
    }
    for &id in v.ships_in(s.star) {
        let Some(r) = v.ship(id) else { continue };
        let player = r.human || r.player.is_some();
        if r.id == s.id
            || !(player || r.look.label == LABEL_RANGER)
            || !v.in_space(r)
            || r.order.kind != OrderKind::Follow
            || r.ai.enemy == 0
            || r.order.obj != r.ai.enemy
        {
            continue;
        }
        // Враг рейнджера мог уйти в гарнизон планеты.
        let Some(t) = v.ship(r.order.obj) else {
            continue;
        };
        let k_to_t = relation::relation(v, s, t);
        let hates = || relation::relation(v, t, r) < v.w.rules.balance.conduct.hostile;
        if k_to_t >= v.w.rules.balance.conduct.ally {
            let check = player || rng.unit() <= v.w.rules.balance.conduct.intervene;
            let aims = (t.order.kind == OrderKind::Follow && t.order.obj == r.id)
                || (t.order.kind == OrderKind::Land && t.order.obj == r.id | OBJ_SHIP_BIT);
            if check && !aims && hates() {
                near.push((r.id, -v.w.rules.balance.conduct.delta));
            }
        } else if k_to_t < v.w.rules.balance.conduct.hostile && hates() {
            near.push((r.id, v.w.rules.balance.conduct.delta));
        }
    }
    near
}

/// «Бой рядом» по правилу корабля: у военного — запись родной планеты (в патч),
/// у прочих — своя запись; `+2` — с обаянием рейнджера, зажим 0…100; при отношении < 10 и без врага (или враг в другой
/// звезде) — враг := рейнджер. У рейнджера, чей напарник (лидер) — этот рейнджер, при новом отношении `≤ 30` —
/// проверка ухода напарника до дерева. Оклик с сохранённой причиной выдаётся при записи решения.
fn near_battle(v: &mut View, c: &mut Ship, near: &[(ShipId, i32)], patch: &mut Patch) {
    for &(rid, d0) in near {
        let Some(i) = v.w.ai.ranger_ids.iter().position(|x| *x == rid) else {
            continue;
        };
        let mut d = d0;
        if d > 0
            && let Some(r) = v.ship(rid)
        {
            let charm = buy::skill_of(v.w, r, 4);
            if charm > 0 {
                d += crate::econ::rd(
                    f64::from(charm) * f64::from(d) * v.w.rules.balance.battle_state.charm,
                );
            }
        }
        let now = if c.look.label == LABEL_MILITARY {
            let Some(now) = v.change_home_attitude(c.ai.home, i, d) else {
                continue;
            };
            patch.home_rel.push((i, d));
            now
        } else {
            let Some(r) = c.ai.relations.get_mut(i) else {
                continue;
            };
            *r = (i32::from(*r) + d).clamp(0, 100) as u8;
            patch.relations.retain(|x| x.0 != i);
            patch.relations.push((i, *r));
            i32::from(*r)
        };
        if c.look.label == LABEL_RANGER
            && c.ai.partner == rid
            && now <= v.w.rules.balance.conduct.partner
        {
            patch.partner_check = true;
        }
        if now < v.w.rules.balance.conduct.hostile {
            let e = c.ai.enemy;
            if e == 0 || v.ship(e).is_none_or(|x| x.star != c.star) {
                c.ai.enemy = rid;
                patch.enemy = Some(rid);
            }
        }
    }
}

/// Следование NPC за кораблём, к которому отношение не хуже «плохого» (`≥ 10`), снимается в начале суток; напарника это
/// не касается. За самим собой — тоже: отношение к себе 100.
fn drops_friendly_follow(v: &View, s: &Ship) -> bool {
    s.order.kind == OrderKind::Follow
        && s.order.obj != s.ai.partner
        && (v.ship(s.order.obj))
            .is_some_and(|t| relation::relation(v, s, t) >= v.w.rules.balance.conduct.hostile)
}

/// Корабль без положительной скорости (нет двигателя или бака, перегруз) теряет в начале суток любой приказ, кроме
/// телепорта; под замком приказов скрипта — нет.
fn drops_stuck_order(v: &View, s: &Ship) -> bool {
    !matches!(s.order.kind, OrderKind::None | OrderKind::Teleport)
        && s.ai.script_absolute == 0
        && v.w.day_speed(s) <= 0.0
}

/// Сглаженные скорости корабля после общей части суток: своя — `(29·своя + S) div 30`, `S` —
/// расчётная скорость с выходом двигателя и признаком форсажа из начала суток; врагов — `(29·врагов + S_врага) div
/// 30`, только если враг есть, в космосе и в этой же звезде (`S_врага` — его расчётная скорость сейчас).
pub(crate) fn smooth_speeds(v: &View, s: &Ship) -> (i32, i32) {
    let own = ((v.w.rules.balance.conduct.window - 1) * s.ai.smooth_speed
        + v.w.day_speed(s) as i32)
        / v.w.rules.balance.conduct.window;
    (own, smooth_enemy(v, s))
}

/// Разбор активности рейнджера-NPC в его сутках — последним в общей части: после тяг износа и «боя рядом», до
/// «невидимого прогресса» и дерева. В повторе суток — с накопленным за прерванный ход, `+2` за саму попытку вымогательства и обиду цели входят.
/// Проверка сроков заданий в повторе ничего нового не даёт — сутки те же.
fn careers_turn(v: &View, s: &mut Ship, rng: &mut ShipRng, patch: &mut Patch) {
    let add = |s: &mut Ship, a: [u8; 3]| {
        for (k, n) in a.into_iter().enumerate() {
            crate::rank::add_activity(s, k, n);
        }
    };
    add(s, std::mem::take(&mut patch.activity));
    for x in patch.extortions.iter_mut().filter(|x| !x.counted) {
        x.counted = true;
        let hurt = v.ship(x.target).filter(|_| x.offended);
        let hurt = hurt.and_then(|t| v.w.offense(t)).map_or(0, |o| o.2);
        add(s, [0, x.act.saturating_add(hurt), 0]);
    }
    if s.ai.activity == [0; 3] {
        return;
    }
    let spent = s.ai.activity;
    s.ai.rng = rng.0;
    let mut became = v.w.analyse_activity(s);
    rng.0 = s.ai.rng;
    if let Some(first) = patch.careers.take() {
        became.splice(0..0, first.became);
    }
    patch.careers = Some(Careers {
        career: s.ai.career,
        advance: s.ai.advance,
        exp: [s.ai.exp, s.ai.free_exp],
        became,
        spent,
        late: patch.rerun,
    });
}

/// Разбор активности рейнджера идёт в самом решении ([`careers_turn`]), а не до суток звезды.
pub(crate) fn careers_in_turn(v: &View, s: &Ship) -> bool {
    let today = i32::try_from(v.w.day).unwrap_or(i32::MAX);
    s.ai.last_day < today && free_ranger(v, s) && takes_turn(v, s)
}

fn smooth_enemy(v: &View, s: &Ship) -> i32 {
    v.ship(s.ai.enemy)
        .filter(|e| s.ai.enemy != 0 && e.star == s.star && v.in_space(e))
        .map_or(s.ai.enemy_speed, |e| {
            ((v.w.rules.balance.conduct.window - 1) * s.ai.enemy_speed + v.speed_of(e) as i32)
                / v.w.rules.balance.conduct.window
        })
}

fn takes_turn(v: &View, s: &Ship) -> bool {
    // Корабль под управлением скрипта — после общей части
    // ИИ не решает. Босс — своя логика после приказа состояния ([`AiBrain::scripted_turn`]), и под замком: приказ тогда не
    // ставится. Без исходника скрипта рейнджер — по таблице видов (`ranger::scripted`). Замок без привязки к скрипту
    // решений не отменяет — только приказ.
    let state = v.w.script_state_order(s.id);
    let boss = v.w.ai.bosses.contains(&s.id);
    has_common_day(s)
        && crate::dom_program::program_on(s) != Some(11)
        && match state {
            Some(o) => boss || (o == crate::scripts::StateOrder::Ai && s.ai.script_absolute == 0),
            None => {
                is_ai_ship(s)
                    || !(v.w.script_bound_to(s.id)
                        || (v.w.ai.script_ships.iter()).any(|b| b.ship == s.id))
            }
        }
}

/// Назначить цели орудий корабля `s` внутри решения: соседи — какими их видит слой, «свой
/// враг» — нынешний враг `s`. Повторный вызов в те же сутки — полное назначение заново.
pub(super) fn aim(v: &View, s: &Ship, rng: &mut ShipRng, patch: &mut Patch) {
    if s.player.is_some() || s.human {
        return;
    }
    patch.aimed = true;
    if let Some(aims) = (v.w).aim_in_turn(v, s, patch.leave_group, rng, &mut patch.reveals) {
        patch.aims = Some(aims);
    }
}

/// То же с врагом `enemy`, которого в копии `s` ещё нет.
pub(super) fn aim_at(v: &View, s: &Ship, enemy: ShipId, rng: &mut ShipRng, patch: &mut Patch) {
    if enemy == s.ai.enemy {
        return aim(v, s, rng, patch);
    }
    let mut c = s.clone();
    c.ai.enemy = enemy;
    aim(v, &c, rng, patch);
}

/// Цели орудий корабля, который решения не проходит, на его месте списка звезды:
/// станция и корабль под скриптом без общей части суток. Возвращает корабль с новыми целями и генератором; доминаторов
/// (им нужны раскрытия серий) и игрока на автопилоте оставляет проходу после решений. Дрон назначает цели в своих сутках,
/// после раскладки ([`World::drone_day`]).
fn aim_in_place(v: &View, s: &Ship) -> Option<Ship> {
    if s.look.label == LABEL_DOMINATOR
        || s.ai.drone.is_some()
        || s.player.is_some()
        || s.human
        || !crate::targets::in_space(s)
    {
        return None;
    }
    let mut rng = ShipRng(s.ai.rng);
    let aims = (v.w).aim_in_turn(v, s, false, &mut rng, &mut Vec::new())?;
    let mut n = s.clone();
    crate::targets::set_aims(&mut n, &aims);
    n.ai.rng = rng.0;
    Some(n)
}

// До первого общения и торговли кораблю нужны лишь его состояние,
// скорость врага и неизменная часть вида звезды. Генератор здесь свой.
// Расчёт для следующего корабля можно начать заранее, а если решение
// соседа уже затронуло его или врага, повторить на актуальном виде.
struct Opening {
    original: Ship,
    smoothed: Ship,
    rng: ShipRng,
    rerun: bool,
    patch: Patch,
}

fn opening(v: &View, original: Ship) -> Opening {
    let s = &original;
    let mut rng = ShipRng(s.ai.rng);
    let mut patch = Patch::default();
    // Общая часть суток — раз в сутки на корабль по «последнему обработанному дню»: повтор
    // суток того же корабля в те же сутки её
    // пропускает — остаётся решение по дереву вида.
    let day = i32::try_from(v.w.day).unwrap_or(i32::MAX);
    let rerun = s.ai.last_day >= day;
    patch.rerun = rerun;
    if !rerun {
        patch.last_day = Some(day);
        // Вышедший сегодня из гарнизона и решающий сегодня же — прибавка здесь (`regress_menu_A`: военные 134, 138, 972,
        // 974, 1049, 1179 — +1 в день выхода; вышедшие в хвосте планеты, после решений, — +0).
        patch.unseen_bump = s.ai.last_day < day && v.w.released_today.get(&s.id) == Some(&v.w.day);
        // Здоровье капитана — первым, до дроида и `F`.
        patch.health = crate::health::npc_day(v.w, s, &mut rng);
    }
    // Общая часть суток: сглаженные скорости обновляются до решений и до покупки на планете.
    let mut smoothed = s.clone();
    // Враг — он сам: снимается при каждом проходе суток.
    if s.ai.enemy == s.id {
        smoothed.ai.enemy = 0;
        patch.enemy = Some(0);
    }
    if let Some((progress, health)) = &patch.health {
        smoothed.gear.health.clone_from(progress);
        smoothed.ai.health = health.clone();
    }
    if !rerun {
        smoothed.ai.days_docked = if s.planet.is_some() || s.docked.is_some() {
            s.ai.days_docked.saturating_add(1)
        } else {
            0
        };
        patch.days_docked = Some(smoothed.ai.days_docked);
        patch.rearm_worn = stay::rearm_due(v, s);
        // «Знание техники» на планете и у станции — до техуровня галактики. В сейвах обеих партий 29 из
        // 29 новорождённых и вышедших из гарнизона (`r007tape_A` 342: пират 1343 на планете 325 — 0, в сутки 343 — 3).
        if let Some(k) = crate::artefacts::learned_tech(v, s) {
            smoothed.gear.tech_knowledge = k;
            patch.tech_knowledge = Some(k);
        }
        // Пират на пиратской планете каждые сутки пишет её «последней планетой посадки», без взлёта: в сейвах
        // `regress_menu_A` 14 из 14, `r007tape_A` 19 из 19 (на планетах коалиции — 0 из 379 и 0 из 189; торговцы на
        // пиратских — 0 из 6). Пират 585 `regress_menu_A` 306 на планете 319: 320 → 319. Под управлением скрипта этого шага
        // нет.
        if s.look.label == LABEL_PIRATE
            && !stay::under_script(v, s)
            && let Some(pid) = s.planet
            && v.w
                .planets
                .get(&pid)
                .is_some_and(|p| p.owner == OWNER_PIRATES)
        {
            smoothed.ai.last_planet = pid;
            patch.last_planet = Some(pid);
        }
        let speeds = smooth_speeds(v, s);
        patch.smooth_speeds = Some(speeds);
        (smoothed.ai.smooth_speed, smoothed.ai.enemy_speed) = speeds;
    }
    if !rerun
        && (smoothed.planet.is_some() || smoothed.docked.is_some())
        && !smoothed.ai.effects.is_empty()
    {
        smoothed.ai.effects.clear();
        patch.effects = Some(Vec::new());
    }
    // Общая часть суток: раскладка «надеть лучшее» до дроида. У доминаторов и станций не делается: их раскладка на мир не
    // влияет — снятого и груза у них нет, надевается то же, что надето.
    // Одна рабочая копия на все последовательные фазы. Исходный корабль
    // остаётся в виде до применения результата.
    let s = &mut smoothed;
    if s.planet.is_none()
        && s.docked.is_none()
        && !rerun
        && matches!(
            s.look.label,
            LABEL_RANGER | LABEL_PIRATE | LABEL_TRANSPORT | LABEL_MILITARY
        )
    {
        // До выбора лучшего предмета судья должен видеть исходный комплект.
        // Не отделяем обе копии Gear и не меняем снимок при пробной раскладке.
        let mut next = s.gear.clone();
        let gear = &mut *next;
        if let Some(log) = buy::arrange_in(v, s, &mut gear.equipment, &mut gear.artifacts) {
            patch.wear_log = log;
            let arts_changed = next.artifacts != s.gear.artifacts;
            if arts_changed || next.equipment != s.gear.equipment {
                patch.arranged = Some(next.equipment.clone());
                if arts_changed {
                    patch.artifacts = Some(next.artifacts.clone());
                }
                s.gear = next;
            }
        }
    } else if !rerun && s.player.is_none() && !s.human && s.ai.drone.is_none() && v.w.wear_codes() {
        // Севший, пристыкованный и доминатор раскладывают снаряжение в общей части так же, но
        // надевают то же: в мире остаются события «снял» и «надел». Место на планете меняет раскладка посадки.
        patch.wear_log = crate::act_places::rewear(s).into();
    }
    // Раскладка общей части кончается полным пересчётом: надетое без мест
    // снимается, из списка подбора уходит то, что захват взять не может. У дрона раскладки в общей части нет.
    if !rerun && s.ai.drone.is_none() {
        let off = v.w.slotless(s);
        if !off.is_empty() {
            for i in off {
                s.gear.equipment[i].installed = false;
            }
            patch.arranged = Some(s.gear.equipment.clone());
        }
    }
    // Рейнджерша — NPC, человек, лицо 25…32 — в начале каждых своих суток, сразу после общей части, предпочитает карьеру
    // торговца; и под скриптом, тяг нет.
    if s.look.label == LABEL_RANGER && s.ai.preference != 0 && crate::ship_talk::female(s) {
        s.ai.preference = 0;
        patch.preference = Some(0);
    }

    Opening {
        original,
        smoothed,
        rng,
        rerun,
        patch,
    }
}

fn decide_ship(v: &mut View, start: Opening) -> (Ship, Outcome) {
    let Opening {
        original,
        smoothed,
        rng,
        rerun,
        patch,
    } = start;
    let result = finish_decision(v, smoothed, rng, rerun, patch);
    (original, result)
}

fn finish_decision(
    v: &mut View,
    mut smoothed: Ship,
    mut rng: ShipRng,
    rerun: bool,
    mut patch: Patch,
) -> Outcome {
    // Предмет в звезде мог измениться за время от заготовки суток до хода корабля.
    if !rerun
        && smoothed.ai.drone.is_none()
        && let Some(list) = v.w.kept_pickups(&smoothed)
    {
        smoothed.ai.pickups.clone_from(&list);
        patch.pickups = Some(list);
    }
    // Скорость решающего — расчётная сейчас, не вчерашняя; в космосе — ещё раз перед деревом.
    smoothed.speed = v.w.day_speed(&smoothed);
    // Первый пересчёт страха торговца — в общей части суток, и на планете, и у станции: цикл угроз по кораблям в космосе звезды от положения корабля может сменить врага.
    // `regress_menu_A` 304…311: транспорт 85 на планете 49 каждые сутки берёт врагом ближайшего из доминаторов 306, 931,
    // 313 по правилу смены врага в цикле — 7 из 7 корабле-суток (85 и 89). В космосе оба пересчёта — в дереве вида.
    if !rerun
        && (smoothed.planet.is_some() || smoothed.docked.is_some())
        && smoothed.look.label == LABEL_TRANSPORT
        && smoothed.player.is_none()
        && !smoothed.human
    {
        let (fear, e) = fear::trader_enemy(v, &smoothed);
        patch.in_fear = Some(fear);
        if let Some(e) = e {
            smoothed.ai.enemy = e;
            patch.enemy = Some(e);
        }
    }
    // Так же у независимого пирата: цикл угроз, давление набега — как в космосе (готовность
    // откупиться от гонящегося врага обнуляет, страх делит пополам).
    if !rerun
        && (smoothed.planet.is_some() || smoothed.docked.is_some())
        && smoothed.look.label == LABEL_PIRATE
        && !pirate::is_clan(&smoothed)
        && smoothed.player.is_none()
        && !smoothed.human
    {
        let (fear, e, pressure) = fear::independent_pirate_once(v, &smoothed);
        if let Some(e) = e {
            smoothed.ai.enemy = e;
            patch.enemy = Some(e);
        }
        patch.in_fear = Some(fear);
        if pressure != smoothed.ai.pressure {
            smoothed.ai.pressure = pressure;
            patch.pressure = Some(pressure);
        }
    }
    let s = &smoothed;
    if s.planet.is_some() || s.docked.is_some() {
        // Страх рейнджера, военного и пирата клана на месте стоянки: дальше в эти сутки его только помнят.
        if !rerun && !s.human && s.player.is_none() {
            match s.look.label {
                LABEL_RANGER => patch.in_fear = Some(fear::ranger_grounded(v, s)),
                LABEL_MILITARY => patch.in_fear = Some(fear::military(v, s)),
                LABEL_PIRATE if pirate::is_clan(s) => {
                    patch.in_fear = Some(fear::clan_pirate(v, s));
                }
                _ => {}
            }
        }
        // Разбор активности — после общей части с тягой здоровья, до дел на месте.
        if !rerun && !patch.script_only && free_ranger(v, &smoothed) {
            careers_turn(v, &mut smoothed, &mut rng, &mut patch);
        }
        let s = &smoothed;
        // Никаких покупок и взлёта. Бак на планете — [`World::script_refuel`], срок тюрьмы — после суток скрипта.
        let act = if patch.script_only {
            stay::droid(v, s, &mut rng, &mut patch);
            if !patch.script_turn {
                stay::script_prison(v, s, &mut patch);
            }
            Act::Keep
        } else {
            patch.refuel = true;
            stay::on_ground(v, s, &mut rng, &mut patch)
        };
        let mut out = Outcome {
            act,
            rng: rng.0,
            patch,
        };
        // Взлёт кораблю без положительной скорости не выдаётся: считаем с
        // купленным за эти сутки.
        if matches!(out.act, Act::Set(Goal::TakeOff))
            && (s.speed <= 0.0 || out.patch.bought.is_some())
        {
            let mut c = s.clone();
            apply_outcome_with(&v.w.rules.balance, &mut c, &out);
            if v.w.day_speed(&c) <= 0.0 {
                out.act = Act::Clear;
            }
        }
        return out;
    }
    let s = &mut smoothed;
    if !rerun && let Some(o) = overload::shed(v, s, &mut rng, v.next_item_id()) {
        o.apply(s);
        // Раскладка артефактов начала суток — уже без выброшенного.
        if patch.artifacts.is_some() {
            patch.artifacts = Some(o.artifacts.clone());
        }
        patch.overload = Some(o);
    }
    progress::before_droid(v, s, rerun);
    // Ремонт корпуса дроидом до решений — дерево видит уже отремонтированный корпус.
    let mut fixed = if rerun { None } else { droid_repair(v, s) };
    // Блок дроида: первая тяга `U` — проверка; `U + 0,01 < сила` — второй тяги (износ дроида)
    // нет, лечат только артефакты-дроиды.
    if fixed.is_some() && blocks_droid(v, s, ShipRng(rng.0).unit()) {
        fixed = None;
        let _ = rng.unit();
        if let Some(hp) = artifact_heal(v, s) {
            patch.hull_hp = Some(hp);
            if let Some(h) = s
                .gear
                .equipment
                .iter_mut()
                .find(|i| i.kind == crate::speed::HULL)
            {
                h.hp = hp;
            }
        }
    }
    if let Some(hp) = fixed {
        patch.hull_hp = Some(hp);
        patch.droid_add = v.hull_points(s).map(|(_, now)| hp - now);
        // common_draws забирает те же две тяги перед деревом решений.
        let mut draws = ShipRng(rng.0);
        let _ = draws.unit();
        patch.droid_wear = droid_wear(v, s, draws.unit());
        if let Some(wear) = patch.droid_wear {
            apply_droid_wear(s, wear);
        }
        if let Some(h) = s
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == crate::speed::HULL)
        {
            h.hp = hp;
        }
    }
    // Начало суток: следование за кораблём, к которому отношение не враждебное, снимается
    // (кроме напарника) до всего прочего.
    // У корабля под скриптом и под его замком приказов следование не снимается, у отпущенного кодом состояния — тоже:
    // начало его суток прошло под скриптом.
    let dropped = !patch.script_only
        && !patch.released
        && ((s.ai.script_absolute == 0
            && drops_friendly_follow(v, s)
            && !(s.look.label == LABEL_RANGER
                && ranger::scripted(v, s) != ranger::Scripted::Free))
            || drops_stuck_order(v, s)
            || (s.ai.script_absolute == 0 && v.in_space(s) && v.w.order_on_packed(&s.order)));
    if dropped {
        s.order = Order::none().keeping_point(&s.order);
        s.ai.absolute = false;
    }
    // Первые тяги суток у NPC в космосе; «бой рядом» — изменения отношения до дерева.
    // У свободного рейнджера дальше — разбор активности и невидимый прогресс.
    let free_ranger = free_ranger(v, s);
    let (leak, wear) = first_draws(v, s, &mut rng, fixed.is_some(), rerun);
    if !rerun {
        patch.leak = leak;
        patch.artifact_wear = crate::wear::wears_artifacts(s).then_some(wear);
        patch.engine_wear = heavy_engine(v, s, &mut rng);
    }
    // Дерево вида сегодня не считается (корабль под скриптом) — первый пересчёт страха суток всё равно идёт: признак, новый враг, давление набега. У прочих оба — в дереве; у
    // отпущенного кодом состояния первый уже прошёл в общей части, до суток скрипта.
    let no_tree = patch.script_only || (s.look.label == LABEL_RANGER && !free_ranger);
    if no_tree && !patch.released && has_fear(s) {
        let r = fear::recount(v, s);
        r.apply(s);
        r.store(&mut patch);
    }
    let released = patch.released;
    // Очередь планет рейнджера строится по этому, первому пересчёту.
    if free_ranger {
        patch.first_fear = Some(if released {
            s.ai.in_fear
        } else {
            fear::ranger(v, s)
        });
    }
    let near = if released {
        Vec::new()
    } else {
        near_draws(v, s, &mut rng)
    };
    if !rerun
        && s.gear
            .artifacts
            .iter()
            .any(|a| a.broken || a.condition != 100.0)
        && crate::wear::mend_artifacts(&mut s.gear.artifacts)
    {
        patch.artifacts = Some(s.gear.artifacts.clone());
    }
    if !rerun && !s.ai.effects.is_empty() {
        v.w.decay_ship_effects(s);
        patch.effects = Some(s.ai.effects.clone());
    }
    if !near.is_empty() {
        near_battle(v, s, &near, &mut patch);
        if patch.partner_check
            && let Some(reason) = World::partner_leave_reason(v, s)
        {
            let leader = s.ai.partner;
            patch.partner_leave = Some((leader, reason));
            World::end_partner_order(s, leader);
        }
    }
    if (rerun || free_ranger) && !released && s.look.label == LABEL_RANGER {
        careers_turn(v, s, &mut rng, &mut patch);
    }
    // В страх и дерево решений идёт рабочая копия после прогресса. Повтор внутри перемирия (ниже) идёт с
    // патчем начатых суток: прогресс в нём уже был.
    if free_ranger && !(rerun && patch.progress.is_some()) {
        progress::in_space(v, s, &mut rng, &mut patch);
    }
    // Дальше решения считают сутки пути по скорости этого момента: нынешние груз и снаряжение, форсаж и выход двигателя
    // начала суток. В поле —
    // посчитанная в начале этой функции, до сброса груза, дроида и прогресса.
    s.speed = v.w.day_speed(s);
    let s = &*s;
    // Босс: ремонт — первым шагом своей логики, уже после дроида, утечки бака и износа. И под управлением скрипта.
    let boss = dominator::boss_series(v.w, s.id);
    let mended;
    let s = match boss {
        Some(series) => {
            patch.serviced = true;
            let mut c = s.clone();
            dominator::service(v.w, &mut c, series);
            mended = c;
            &mended
        }
        None => s,
    };
    // Выкуп за мир пирата и рейнджера в страхе: после очереди планет и страха, до
    // разговоров боя и назначения целей. Враг — игрок: оклик; NPC — его ответ сразу, согласие — деньги врагу и
    // перемирие (у врага — в конце решений звезды). Повтор: принятый выкуп — пересчёт страха и нового
    // врага, в страхе — вся попытка заново в тот же день; у пирата клана повтора нет.
    // Транспорт — тоже, и NPC-врагу: страх — второй пересчёт суток (цикл угроз
    // может сменить врага — предложение идёт уже новому), после принятого — пересчёт, врагом становится ближайший из
    // оставшихся преследователей, при страхе — новое предложение. Тяг до п. 3.1 у торговца нет, поэтому это здесь.
    // Пересчёт страха суток у рейнджера, независимого пирата и транспорта — здесь; дерево берёт его итог.
    if patch.script_only {
        // Сутки скрипта — вместо решения: цели орудий ставят его приказы состояния, после кода
        // ([`World::script_ship_day`]); скрипт сегодня не идёт — на том же месте списка.
        if !patch.script_turn && !v.w.aims_held(s) {
            aim(v, s, &mut rng, &mut patch);
        }
        return Outcome {
            act: Act::Keep,
            rng: rng.0,
            patch,
        };
    }
    let ransomed;
    patch.fear_done = None;
    let transport = s.look.label == LABEL_TRANSPORT && s.player.is_none() && !s.human;
    let s = if (matches!(s.look.label, LABEL_PIRATE | LABEL_RANGER)
        && !(s.look.label == LABEL_RANGER && ranger::scripted(v, s) != ranger::Scripted::Free))
        || transport
    {
        let clan = s.look.label == LABEL_PIRATE && pirate::is_clan(s);
        let mut cur: Option<Ship> = None;
        // И страх, и враг, которому предлагают, — из одного пересчёта, стоящего прямо перед предложением: в начале суток это второй, у отпущенного скриптом первый
        // уже прошёл выше, в повторе — ровно один. Пират 760 с прежним врагом 1324 откупается от гонящегося за ним
        // торговца 384.
        let mut once = patch.released || no_tree;
        loop {
            let me = cur.as_ref().unwrap_or(s);
            let afraid = if clan {
                fear::of(v, me)
            } else {
                let r = if once {
                    fear::recount(v, me)
                } else {
                    fear::recount_twice(v, me)
                };
                once = true;
                r.store(&mut patch);
                patch.fear_done = Some(r.fear);
                if r.enemy.is_some() || r.pressure.is_some() {
                    let mut c = me.clone();
                    r.apply(&mut c);
                    cur = Some(c);
                }
                r.fear
            };
            if !afraid {
                break;
            }
            let me = cur.as_ref().unwrap_or(s);
            let Some(x) = extort::ransom(v, me, &mut rng, &patch.hails, &mut patch.activity) else {
                break;
            };
            let (to, money) = match x {
                extort::Ransom::Hail(h) => {
                    patch.hails.push(h);
                    break;
                }
                extort::Ransom::Npc {
                    to,
                    money,
                    yes,
                    recount,
                } => {
                    patch.ransom.push((to, money, yes, recount));
                    if let Some(r) = recount
                        && let Some(mut t) = v.ship(to).cloned()
                    {
                        r.apply(&mut t);
                        v.put(t);
                    }
                    if !yes {
                        break;
                    }
                    (to, money)
                }
            };
            // Перемирие ставит согласившийся `to`: у
            // предлагающего поле «перемирие» не меняется.
            let mut c = me.clone();
            c.ai.money = c.ai.money.saturating_sub(money);
            if c.ai.enemy == to {
                c.ai.enemy = 0;
            }
            // Перемирие снимает давление набега у обоих.
            if c.ai.pressure != 0.0 {
                c.ai.pressure = 0.0;
                patch.pressure = Some(0.0);
            }
            if let Some(mut t) = v.ship(to).cloned() {
                t.ai.money = t.ai.money.saturating_add(money);
                t.ai.truce = c.id;
                t.ai.pressure = 0.0;
                if t.ai.enemy == c.id {
                    t.ai.enemy = 0;
                }
                crate::targets::drop_aims_at(&mut t, c.id);
                // Перемирие снимает у согласившегося следование за предлагающим: кто решает позже, решает уже без него; кто уже решил — сутки заново при применении (`World::truce_pair`).
                crate::ship_talk::stop_following(&mut t, c.id);
                v.grateful(&mut t, &c);
                v.put(t);
            }
            // Нового врага ставит пересчёт страха в начале следующего круга; у пирата клана повтора нет.
            patch.money = Some(c.ai.money);
            patch.enemy = Some(c.ai.enemy);
            cur = Some(c);
            if clan {
                break;
            }
        }
        match cur {
            Some(c) => {
                ransomed = c;
                &ransomed
            }
            None => s,
        }
    } else {
        s
    };
    // Цели орудий — внутри решения, до выбора врага и погони: рейнджер — после страха
    // и выкупа, до поиска напарника, с врагом цикла угроз; обычный военный — сразу после страха. Пират и торговец —
    // ниже, после разговора в бою; флагман, доминаторы — в своих деревьях.
    if free_ranger {
        let enemy = fear::ranger_day(v, s, &patch).1.unwrap_or(s.ai.enemy);
        aim_at(v, s, enemy, &mut rng, &mut patch);
    } else if s.look.label == LABEL_MILITARY && s.ai.sub_kind != 1 {
        aim(v, s, &mut rng, &mut patch);
    }
    // Уход напарника — в сутках самого ведомого, после целей орудий и перед вербовкой: дальше он
    // решает уже без лидера и в тот же день зовёт нового.
    let parted;
    let s = if free_ranger && let Some(gone) = World::partner_leaves_in_turn(v, s) {
        patch.partner_leave = Some(gone);
        let mut c = s.clone();
        World::end_partner_order(&mut c, gone.0);
        parted = c;
        &parted
    } else {
        s
    };
    // Вербовка напарника свободным рейнджером в космосе: шаг подготовки после назначения
    // целей и проверки ухода напарника — до вымогательства и просьбы о помощи в начале дерева.
    if s.look.label == LABEL_RANGER && ranger::scripted(v, s) == ranger::Scripted::Free {
        ranger::recruit(v, s, &mut rng, &mut patch);
    }
    // Вымогательство в начале дерева пирата и свободного рейнджера: груз выпадает
    // сразу и виден дальше в этот ход. Согласие — перемирие, а внутри него сутки вымогателя заново: он следовал за целью
    // (так требует `extort::due`), приказ снят («Перемирие и повторный ход»; суточной части в повторе нет). Затем
    // прерванный ход идёт дальше: за груз — с полётом к цели «абсолютно» поверх приказа повтора, за деньги — с ним.
    let mut extorted_to: Option<(Act, bool)> = None;
    let extorted;
    // Ведомый, чьи сутки кончит ранняя проверка, до разговоров не доходит.
    let repeats = s.look.label == LABEL_RANGER
        && ranger::scripted(v, s) == ranger::Scripted::Free
        && ranger::follower_done(v, s, &patch);
    let target = (matches!(s.look.label, LABEL_PIRATE | LABEL_RANGER)
        && !repeats
        && !(s.look.label == LABEL_RANGER && ranger::scripted(v, s) != ranger::Scripted::Free))
        .then(|| extort::due(v, s).and_then(|id| v.ship(id).cloned()))
        .flatten();
    // Цель — игрок: оклик, вымогатель держит приказ до ответа.
    if let Some(t) = target.as_ref().filter(|t| t.player.is_some()) {
        extort::demand(v, s, t, &mut rng, &mut patch);
    }
    let s = if let Some(t) = target.filter(|t| t.player.is_none())
        && let Some(mut x) = extort::attempt(v, s, &t, &mut rng, patch.next_item_id(v))
    {
        x.applied = true;
        v.apply_extortion(&x);
        let mut c = s.clone();
        let gain = x.paid.then_some((x.goods, x.pos));
        if x.paid {
            c.ai.money = extort::settle(s, &s.order, &x, &mut patch);
            c.ai.truce = x.target;
            if c.ai.enemy == x.target {
                c.ai.enemy = 0;
            }
        }
        patch.extortions.push(x);
        if let Some((goods, pos)) = gain {
            let again = day_again(v, &mut c, &mut rng, &mut patch);
            if goods && c.speed <= 0.0 {
                // Стоящему полёт за грузом не ложится и прежний приказ снимает.
                c.order.clear();
                c.ai.absolute = false;
                extorted_to = Some((Act::Clear, false));
            } else if goods {
                let fly = Goal::Fly(pos);
                c.order = fly.order();
                c.ai.absolute = true;
                extorted_to = Some((Act::Set(fly), true));
            } else {
                let act = match again {
                    Act::Set(g) => Act::Set(g),
                    _ => Act::Clear,
                };
                extorted_to = Some((act, c.ai.absolute));
            }
        }
        extorted = c;
        &extorted
    } else {
        s
    };
    // Просьба о помощи в «разговоре»: после вымогательства, до дерева вида.
    // Согласие хоть одного делает следование просящего абсолютным — дерево видит уже такой приказ. Обиду цели на
    // рейнджера видит и он сам дальше в этот ход.
    let mut helped_to = None;
    let mut pursued = false;
    let helped;
    let s = if !repeats
        && !(s.look.label == LABEL_RANGER && ranger::scripted(v, s) != ranger::Scripted::Free)
        && let Some(t) = help::talk_due(v, s).and_then(|id| v.ship(id)).cloned()
    {
        let got = help::ask(v, s, &t, &mut rng, &mut patch);
        for x in patch.slights.iter_mut().filter(|x| !x.1) {
            v.apply_slight(x.0, s.id);
            x.1 = true;
        }
        if got.is_empty() {
            s
        } else {
            patch.helpers.extend(got);
            let mut c = s.clone();
            match help::hero_joins(v, s, t.id, &mut patch) {
                Some(true) => {
                    pursued = true;
                    c.order.clear();
                    c.ai.absolute = false;
                }
                Some(false) => {}
                None => {
                    helped_to = Some(t.id);
                    c.ai.absolute = true;
                }
            }
            helped = c;
            &helped
        }
    } else {
        s
    };
    match s.look.label {
        LABEL_TRANSPORT => aim(v, s, &mut rng, &mut patch),
        // Врага независимого пирата может сменить цикл угроз страха.
        LABEL_PIRATE => {
            let changed = (!pirate::is_clan(s))
                .then(|| fear::independent_pirate_day(v, s, &patch).1)
                .flatten();
            aim_at(v, s, changed.unwrap_or(s.ai.enemy), &mut rng, &mut patch);
        }
        _ => {}
    }
    // Без положительной скорости дерево идёт целиком, со всеми тягами и записями — не
    // ложатся только приказы движения ([`tree::Tree::set`] и ниже). У стоящего босса — миссия и вторжения.
    let mut act = if s.speed <= 0.0 && boss.is_some() {
        dominator::standing(v, s, &mut rng, &mut patch);
        Act::Keep
    } else {
        match s.look.label {
            LABEL_DOMINATOR => dominator::decide(v, s, &mut rng, &mut patch),
            LABEL_TRANSPORT => trader::decide(v, s, &mut rng, &mut patch),
            LABEL_MILITARY => military::decide(v, s, &mut rng, &mut patch),
            LABEL_PIRATE => pirate::decide(v, s, &mut rng, &mut patch),
            LABEL_RANGER => ranger::decide(v, s, &mut rng, &mut patch),
            _ => Act::Keep,
        }
    };
    // Дерево целей не назначало: Келлер — последним делом; стоящий босс и рейнджер под скриптом дерева не проходят.
    if !patch.aimed {
        aim(v, s, &mut rng, &mut patch);
    }
    if (dropped || pursued) && act == Act::Keep {
        act = Act::Clear;
    }
    // Абсолютность, выданная согласием на просьбу в разговоре, держится, если дерево приказ не тронуло.
    if let Some(t) = helped_to
        && act == Act::Keep
    {
        act = Act::Set(Goal::Follow(t, 1));
        patch.absolute = true;
    }
    // Приказ, выданный вымогательством (полёт за грузом или приказ повтора), держится, если дерево его не сменило.
    if let Some((given, absolute)) = extorted_to
        && act == Act::Keep
    {
        act = given;
        patch.absolute = absolute;
    }
    // Полёт, посадка и прыжок стоящему не выданы, а прежний приказ снят.
    if s.speed <= 0.0 && matches!(act, Act::Set(g) if !matches!(g, Goal::Follow(..))) {
        act = Act::Clear;
        patch.absolute = false;
    }

    Outcome {
        act,
        rng: rng.0,
        patch,
    }
}

/// Рейнджер, которого ведёт обычный ИИ, а не скрипт.
pub(crate) fn free_ranger(v: &View, s: &Ship) -> bool {
    s.look.label == LABEL_RANGER && ranger::scripted(v, s) == ranger::Scripted::Free
}

/// Сутки вымогателя `c`, следовавшего за заплатившей целью, заново внутри перемирия: приказ снят, решение — без суточной части. В `c` — корабль после повтора, с ним идёт дальше
/// прерванный ход. Возвращает итог повтора.
fn day_again(v: &mut View, c: &mut Ship, rng: &mut ShipRng, patch: &mut Patch) -> Act {
    let rerun = std::mem::replace(&mut patch.rerun, true);
    patch.repeats += 1;
    c.order.clear();
    c.ai.absolute = false;
    // settle уже наметил сброс давления по перемирию. Повтор и проверка отступления
    // ещё видят прежнее давление, сброс идёт после повтора.
    if c.ai.pressure != 0.0 {
        patch.pressure = None;
    }
    let again = finish_decision(v, c.clone(), *rng, true, std::mem::take(patch));
    *rng = ShipRng(again.rng);
    *patch = again.patch;
    patch.rerun = rerun;
    (c.order, c.ai.absolute) = match again.act {
        Act::Set(g) => (g.order(), patch.absolute),
        _ => (Order::none(), false),
    };
    take_patch(c, patch);
    // Вымогательства самого повтора прерванный ход уже видит: у цели взято, счётчик номеров сдвинут.
    for x in patch.extortions.iter_mut().filter(|x| !x.applied) {
        x.applied = true;
        v.apply_extortion(x);
    }
    // Давление набега перемирие снимает после повтора (п. 7).
    if c.ai.pressure != 0.0 {
        c.ai.pressure = 0.0;
        patch.pressure = Some(0.0);
    }
    again.act
}

/// Удача вымогательства при выборе врага; `prev` — прежний враг, он и возвращается: `patch.enemy`. Приказ
/// меняется в `tree`. Вымогатель следовал за этой самой целью — его сутки заново, как и у попытки в начале дерева;
/// возвращает корабль, с которым прерванный ход идёт дальше.
fn picked_paid(
    v: &mut View,
    s: &Ship,
    mut x: extort::Extortion,
    prev: ShipId,
    (rng, patch, tree): (&mut ShipRng, &mut Patch, &mut tree::Tree),
) -> Option<Ship> {
    extort::settle(s, &tree.cur, &x, patch);
    let prev = if prev == x.target { 0 } else { prev };
    let chased = tree.kind() == OrderKind::Follow && tree.cur.obj == x.target;
    if !chased {
        x.move_extorter(tree);
        patch.extortions.push(x);
        patch.enemy = Some(prev);
        return None;
    }
    x.applied = true;
    v.apply_extortion(&x);
    let mut c = s.clone();
    take_patch(&mut c, patch);
    // Давление набега перемирие снимает только после повтора (п. 7): сам повтор решает ещё с прежним.
    c.ai.pressure = s.ai.pressure;
    // Найденный враг — сама цель, перемирие его сняло: повтор идёт без врага.
    c.ai.enemy = 0;
    patch.enemy = Some(0);
    let fly = x.goods.then_some(queue::Goal::Fly(x.pos));
    patch.extortions.push(x);
    match (fly, day_again(v, &mut c, rng, patch)) {
        (Some(g), _) => tree.set(g, true),
        (None, Act::Set(g)) => tree.set(g, c.ai.absolute),
        _ => tree.clear(),
    }
    c.ai.enemy = prev;
    patch.enemy = Some(prev);
    Some(c)
}

/// Записать в корабль то, что ход уже решил (`patch`), кроме приказа: с этим идёт повтор и ход после него.
fn take_patch(c: &mut Ship, patch: &Patch) {
    c.ai.enemy = patch.enemy.unwrap_or(c.ai.enemy);
    c.ai.money = patch.money.unwrap_or(c.ai.money);
    c.ai.truce = patch.truce.unwrap_or(c.ai.truce);
    c.ai.pressure = patch.pressure.unwrap_or(c.ai.pressure);
    c.ai.in_fear = patch.in_fear.unwrap_or(c.ai.in_fear);
    c.afterburner = patch.afterburner.unwrap_or(c.afterburner);
    (c.ai.rank, c.ai.rank_points) = patch.rank.unwrap_or((c.ai.rank, c.ai.rank_points));
    if let Some(l) = &patch.pickups {
        c.ai.pickups.clone_from(l);
    }
    for &(i, r) in &patch.relations {
        if let Some(x) = c.ai.relations.get_mut(i) {
            *x = r;
        }
    }
    if let Some(o) = &patch.overload {
        o.apply(c);
    }
    // Разбор до дерева (не из повтора) в рабочей копии уже есть.
    if let Some(k) = patch.careers.as_ref().filter(|k| k.late) {
        k.apply(c);
    }
}

/// Тот же приказ: вид и объект (у полёта — точка в пределах точности `f32`, у следования — и режим слежения).
fn same_order(a: &Order, b: &Order) -> bool {
    a.kind == b.kind
        && match a.kind {
            OrderKind::Fly => (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3,
            OrderKind::Follow => a.obj == b.obj && a.state & 0xFF == b.state & 0xFF,
            OrderKind::None | OrderKind::TakeOff => true,
            _ => a.obj == b.obj,
        }
}

/// Пополнить ракеты и торпеды по итогу суток: на стоянке — все, вдали от игрока — надетые; купленные сегодня (`fresh`) — со
/// своим боезапасом.
fn rearm_gear(s: &mut Ship, p: &Patch, fresh: &[u32]) {
    for it in (s.gear.equipment.iter_mut()).filter(|i| !fresh.contains(&i.id)) {
        if p.rearm || (p.rearm_worn && it.installed) {
            stay::rearm(it);
        }
    }
}

fn apply_outcome_with(rules: &crate::balance::Balance, s: &mut Ship, o: &Outcome) -> Option<Order> {
    s.ai.rng = o.rng;
    // Разбор активности своих суток — раньше прогресса, дел и новой активности дня.
    if let Some(k) = o.patch.careers.as_ref().filter(|k| !k.late) {
        k.apply(s);
    }
    // Удавшееся вымогательство у того, за кем корабль следовал, приказ сняло; новый — итог решения ниже.
    if let Some(x) = o.patch.extortions.iter().find(|x| x.paid)
        && crate::ship_talk::follows(s, x.target)
    {
        s.order.clear();
        s.ai.absolute = false;
    }
    if let Some(effects) = &o.patch.effects {
        s.ai.effects.clone_from(effects);
    }
    if let Some((leader, _)) = o.patch.partner_leave {
        World::end_partner_order(s, leader);
    }
    // Раскладка в космосе: снаряжение и пересчёт показателей (скорость).
    if let Some(eq) = &o.patch.arranged {
        s.gear.equipment = eq.clone();
        s.ai.speed_recalc = true;
    }
    // Снимок сброса — до ремонта, утечки бака и починки артефактов: их итог ложится поверх, а не теряется под ним.
    if let Some(x) = &o.patch.overload {
        x.apply(s);
    }
    if let Some(a) = o
        .patch
        .artifacts
        .as_ref()
        .or_else(|| o.patch.bought.as_ref()?.artifacts.as_ref())
    {
        s.gear.artifacts = a.clone();
        s.ai.speed_recalc = true;
    }
    // Снаряжение после покупки (корпус в нём ещё до ремонта — ремонт ниже).
    if let Some(b) = &o.patch.bought {
        s.gear.equipment = b.equipment.clone();
        // Взлёт после покупки строится с пересчитанной скоростью.
        s.ai.speed_recalc |= !b.bought.is_empty();
        crate::model::World::sync_hull_look(s);
    }
    // Ремонт шёл до покупки: купленный корпус целый.
    let fresh: &[u32] = o.patch.bought.as_ref().map_or(&[], |b| b.bought.as_slice());
    if let Some(hp) = o.patch.hull_hp
        && let Some(h) = s
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == crate::speed::HULL && !fresh.contains(&i.id))
    {
        h.hp = hp;
    }
    if o.patch.leak > 0
        && let Some(t) = s
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == crate::speed::TANK && i.installed && !fresh.contains(&i.id))
    {
        t.fuel = t.fuel.saturating_sub(o.patch.leak);
    }
    // Заправка шла до покупки: купленный бак — со своим топливом (рейнджер 678 `r007tape_A` 353: новый бак 34 из 41).
    if o.patch.refuel
        && let Some(t) = s
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == crate::speed::TANK && i.installed && !fresh.contains(&i.id))
    {
        t.fuel = u32::from(t.cap);
    }
    // Боезапас — следом за заправкой, тоже до покупки.
    rearm_gear(s, &o.patch, fresh);
    if let Some(p) = o.patch.prison {
        s.ai.prison = p;
    }
    if o.patch.arrest.is_some() {
        s.ai.system_wins[1] = 0;
        s.ai.system_wins[2] = 0;
    }
    if let Some(x) = o.patch.standing {
        s.ai.standing = x;
    }
    if let Some(fl) = &o.patch.flag_nodes {
        military::apply_flag_nodes_with(&rules.decay, s, fl);
    }
    if let Some(r) = o.patch.rank {
        (s.ai.rank, s.ai.rank_points) = r;
    }
    // Опыт, звание, победы, награды прогресса — до тренировки (её итог уже включает опыт прогресса).
    if let Some(p) = &o.patch.progress {
        p.apply_state(s);
    }
    if let Some(n) = &o.patch.nodes_in {
        n.apply(s);
    }
    if let Some(wear) = o.patch.droid_wear
        && !o.patch.overload.as_ref().is_some_and(|x| x.worn)
    {
        apply_droid_wear(s, wear);
    }
    if let Some(a) = o.patch.afterburner {
        s.afterburner = a;
        s.ai.speed_recalc = true;
    }
    if let Some((own, enemy)) = o.patch.smooth_speeds {
        s.ai.smooth_speed = own;
        s.ai.enemy_speed = enemy;
    }
    if let Some(queue) = &o.patch.planet_queue {
        s.ai.planet_queue = Some(queue.clone());
    }
    s.ai.to_destroy |= o.patch.to_destroy;
    if let Some(days) = o.patch.days_docked {
        s.ai.days_docked = days;
    }
    if let Some(p) = o.patch.last_planet {
        s.ai.last_planet = p;
    }
    if let Some(d) = o.patch.last_day {
        s.ai.last_day = d;
    }
    if let Some(p) = o.patch.preference {
        s.ai.preference = p;
    }
    if o.patch.unseen_bump {
        s.ai.no_player_days = s.ai.no_player_days.saturating_add(1);
    }
    if let Some(k) = o.patch.tech_knowledge {
        s.gear.tech_knowledge = k;
    }
    if let Some((progress, health)) = &o.patch.health {
        s.gear.health.clone_from(progress);
        s.ai.health = health.clone();
    }
    if o.patch.speed_recalc {
        s.ai.speed_recalc = true;
    }
    if o.patch.refresh {
        // Признак форсажа начала суток общая часть уже сняла.
        if o.patch.afterburner.is_none() && s.player.is_none() && !s.human {
            s.afterburner = false;
        }
        s.ai.speed_recalc = true;
    }
    if let Some(t) = o.patch.truce {
        s.ai.truce = t;
    }
    if let Some(m) = o.patch.money {
        s.ai.money = m;
    }
    if let Some(e) = o.patch.enemy {
        s.ai.enemy = e;
    }
    for &(i, r) in &o.patch.relations {
        if let Some(x) = s.ai.relations.get_mut(i) {
            *x = r;
        }
    }
    if let Some(g) = o.patch.group_step {
        s.ai.group_step = g;
    }
    if o.patch.leave_group {
        s.ai.group_step = 0;
    }
    if let Some(p) = o.patch.pressure {
        s.ai.pressure = p;
    }
    if let Some(fear) = o.patch.in_fear {
        s.ai.in_fear = fear;
    }
    if let Some(l) = &o.patch.pickups {
        s.ai.pickups = l.clone();
    }
    if let Some(t) = &o.patch.trade {
        s.ai.cargo = t.cargo;
        s.ai.money = t.money;
        s.gear.cargo = t.weight;
        // Торговая активность NPC-рейнджера: покупка у места +8, продажа месту +2.
        if s.look.label == LABEL_RANGER && s.player.is_none() {
            let n = u32::from(t.deals[0]) * rules.conduct.activity
                + u32::from(t.deals[1]) * rules.conduct.small;
            crate::rank::add_activity(s, crate::rank::TRADER, n.min(100) as u8);
        }
    }
    // Разбор активности в повторе — после «невидимого прогресса» (его опыт в итоге уже есть), до активности остатка хода.
    if let Some(k) = o.patch.careers.as_ref().filter(|k| k.late) {
        k.apply(s);
    }
    for (k, n) in o.patch.activity.iter().enumerate() {
        if *n > 0 {
            crate::rank::add_activity(s, k, *n);
        }
    }
    if let Some(b) = &o.patch.bought {
        s.ai.money = b.money;
        s.ai.wealth = b.wealth;
        s.ai.smooth = b.smooth;
    }
    s.ai.money = s.ai.money.saturating_add(o.patch.income);
    // Деньги и снаряжение прогресса — поверх покупки.
    if let Some(p) = &o.patch.progress {
        // Комплект прогресса снят до обслуживания. Повторяем его только для предметов,
        // бывших в комплекте до покупки и прогресса, даже если раскладка мест изменилась.
        let previous = p
            .equipment
            .as_ref()
            .map(|_| std::mem::take(&mut s.gear.equipment));
        p.apply_goods(s);
        if let Some(previous) = previous {
            for item in &mut s.gear.equipment {
                if fresh.contains(&item.id) {
                    continue;
                }
                if let Some(old) = previous
                    .iter()
                    .find(|x| x.id == item.id && x.kind == item.kind)
                {
                    if o.patch.refuel && item.kind == crate::speed::TANK && old.installed {
                        item.fuel = u32::from(item.cap);
                    }
                    if o.patch.rearm || (o.patch.rearm_worn && old.installed) {
                        stay::rearm(item);
                    }
                }
            }
        }
    }
    if let Some(aims) = &o.patch.aims {
        crate::targets::set_aims(s, aims);
    }
    // Под замком приказов скрипта решения и тяги идут, но ни один приказ не ставится.
    let locked = s.ai.script_absolute != 0;
    let order = match o.act {
        _ if locked => None,
        Act::Keep => None,
        Act::Clear => (s.order.kind != OrderKind::None).then(Order::none),
        Act::Set(g) => {
            Some(g.order()).filter(|o| o.kind == OrderKind::TakeOff || !same_order(o, &s.order))
        }
    };
    // Состояние приказа «посадка» (сейвы обеих партий). Посадка в космосе, оставшаяся после решения суток, — с 0:
    // посадка → та же посадка с прежним 1 — 6 из 6 с 0 (`r007tape_A` 345: транспорт 34 к планете 15). Новая посадка в
    // подготовке звезды игрока сохраняет прежнее состояние — в [`World::give_order`].
    let rerun = o.patch.last_day.is_none();
    if order.is_none()
        && !o.patch.script_only
        && !rerun
        && s.order.kind == OrderKind::Land
        && !matches!(o.act, Act::Clear)
        && !locked
        && s.planet.is_none()
        && s.docked.is_none()
    {
        s.order.state = 0;
    }
    // Выданный заново тот же приказ тоже записывает признак «абсолютный» ветви.
    if !locked && (order.is_some() || matches!(o.act, Act::Set(_))) {
        s.ai.absolute = o.patch.absolute;
    }
    order
}

/// Келлер, новое состояние его ГПСЧ и запуск миссии: звезда цели и атака ли это ([`keller::launch`]).
type KellerTurn = (ShipId, u32, Option<(StarId, bool)>);

/// Решение Келлера `k` в гипере: из своих дел там у него только тяги миссии.
/// Возвращает Келлера, новое состояние его ГПСЧ и звезду цели, если миссия запущена.
fn keller_hyper_decision(v: &View, k: ShipId) -> Option<KellerTurn> {
    let mut rng = ShipRng(v.ship(k)?.ai.rng);
    let target = keller::launch(v, &mut rng);
    Some((k, rng.0, target))
}

/// Решение Келлера в гипере — в мир: ГПСЧ и запуск миссии (состояние 1, звезда цели).
fn apply_keller_hyper(world: &mut World, x: Option<KellerTurn>) {
    let Some((k, rng, target)) = x else {
        return;
    };
    if let Some(s) = world.ships.get_mut(&k) {
        s.ai.rng = rng;
    }
    if let Some((t, attack)) = target {
        (world.ai.keller_state, world.ai.keller_star) = (1, t);
        if attack {
            galaxy::analyzer_news(world, keller::ANALYZER_KEY, t);
        }
    }
}

/// Босс в гипере: дерева у него там нет, а починка и заправка, у Келлера и миссия — есть.
fn boss_in_hyper(w: &World, id: ShipId) -> bool {
    dominator::boss_series(w, id).is_some()
        && (w.ships.get(&id)).is_some_and(|s| s.hyper && !s.human && s.player.is_none())
}

/// Здоровье капитанов кораблей `ids` в гипере — первым шагом общей
/// части, раз в сутки. Там же рейнджерша-NPC предпочитает карьеру торговца.
fn hyper_health(world: &mut World, ids: &[ShipId]) {
    let day = i32::try_from(world.day).unwrap_or(i32::MAX);
    for &id in ids {
        let Some(s) = world.ships.get(&id).filter(|s| s.ai.last_day < day) else {
            continue;
        };
        let mut rng = ShipRng(s.ai.rng);
        let health = crate::health::npc_day(world, s, &mut rng);
        let trader = s.look.label == LABEL_RANGER && crate::ship_talk::female(s);
        if let Some(s) = world.ships.get_mut(&id) {
            s.ai.rng = rng.0;
            if let Some((progress, health)) = health {
                s.gear.health = progress;
                s.ai.health = health;
            }
            if trader {
                s.ai.preference = 0;
            }
        }
    }
}

/// Общая часть суток кораблей в гипере, что тянет из их генераторов: лечение дроидом — `U` проверки
/// блока, при прохождении `U` износа, — и утечка сломанного бака.
fn hyper_common(world: &mut World, ids: &[ShipId]) {
    type Fix = (ShipId, u32, Option<HyperDroid>);
    let fixes: Vec<Fix> = {
        let v = View::light(world);
        (ids.iter())
            .filter_map(|id| world.ships.get(id))
            .filter_map(|s| {
                let hp = droid_repair(&v, s)?;
                let mut rng = ShipRng(s.ai.rng);
                if blocks_droid(&v, s, rng.unit()) {
                    let fix = artifact_heal(&v, s).map(|hp| (hp, None));
                    return Some((s.id, rng.0, fix));
                }
                let wear = if s.look.label == LABEL_DOMINATOR {
                    None
                } else {
                    droid_wear(&v, s, rng.unit())
                };
                Some((s.id, rng.0, Some((hp, wear))))
            })
            .collect()
    };
    for (id, r, fix) in fixes {
        let Some(s) = world.ships.get_mut(&id) else {
            continue;
        };
        s.ai.rng = r;
        if let Some((hp, wear)) = fix {
            if let Some(h) = s
                .gear
                .equipment
                .iter_mut()
                .find(|i| i.kind == crate::speed::HULL)
            {
                h.hp = hp;
            }
            if let Some(w) = wear {
                apply_droid_wear(s, w);
            }
        }
    }
    let leaks: Vec<(ShipId, u32, u32)> = {
        let v = View::light(world);
        (ids.iter())
            .filter_map(|id| world.ships.get(id))
            .filter_map(|s| {
                let mut rng = ShipRng(s.ai.rng);
                let loss = leak(&v, s, &mut rng);
                (loss > 0).then_some((s.id, rng.0, loss))
            })
            .collect()
    };
    for (id, r, loss) in leaks {
        let Some(s) = world.ships.get_mut(&id) else {
            continue;
        };
        s.ai.rng = r;
        for t in
            (s.gear.equipment.iter_mut()).filter(|i| i.kind == crate::speed::TANK && i.installed)
        {
            t.fuel = t.fuel.saturating_sub(loss);
        }
    }
}

/// Миссия Келлера и эскорт Бертора из решения корабля `id` — в мир.
fn apply_dominator_patch(world: &mut World, id: ShipId, patch: &Patch) {
    if let Some((st, target)) = patch.keller {
        (world.ai.keller_state, world.ai.keller_star) = (st, target);
    }
    if let Some(t) = patch.keller_attack {
        galaxy::analyzer_news(world, keller::ANALYZER_KEY, t);
    }
    if let Some(g) = patch.escort_galaxy {
        world.ai.rng = g;
        dominator::escort(world, id, &patch.escort);
    }
}

/// Зерна Клигов эскорта: по `I[100000, 2³¹ − 1]` генератора галактики на каждого, в момент
/// решения Бертора — следующие наборы и зерна звезды видят уже сдвинутый генератор.
fn escort_seeds(v: &mut View, patch: &mut Patch) {
    if patch.escort.is_empty() {
        return;
    }
    let mut g = ShipRng(v.galaxy_rng());
    for x in patch.escort.iter_mut() {
        *x = g.int(100_000, i32::MAX) as u32;
    }
    v.set_galaxy_rng(g.0);
    patch.escort_galaxy = Some(g.0);
}

/// Генераторы мира после набора предложений: планеты либо станции и звезды, галактики.
fn apply_set_rngs(world: &mut World, set: &shop::OfferSet) {
    match set.station {
        Some(d) => {
            if let Some(x) = world.ships.get_mut(&d.ship) {
                x.ai.rng = d.rng;
            }
            if let Some(st) = world.stars.get_mut(&d.star) {
                st.rng = d.star_rng;
            }
            // Опорные планеты корпусов вида 13.
            for &(pid, r) in &set.ref_planets {
                if let Some(p) = world.planets.get_mut(&pid) {
                    p.ai.rng = r;
                }
            }
        }
        None => {
            if let Some(p) = world.planets.get_mut(&set.planet) {
                p.ai.rng = set.planet_rng;
            }
        }
    }
    world.ai.rng = set.galaxy_rng;
}

/// Вымогательство в мире: новое состояние цели, выпавший груз, счётчик номеров предметов.
/// Записать итог вымогательства в мир (ответ игрока на оклик, `hail.rs`). `truce` — как у [`apply_extortion`].
pub(crate) fn apply_extortion_now(world: &mut World, x: &extort::Extortion, truce: Option<ShipId>) {
    apply_extortion(world, x, truce, &mut Vec::new());
}

impl World {
    /// Записать цели, назначенные в обходе решений ([`aim_in_place`]): `n` — корабль слоя с ними, `from` — его генератор до
    /// тяг назначения.
    fn put_aims(&mut self, id: ShipId, from: u32, n: &Ship) {
        if let Some(s) = self.ships.get_mut(&id) {
            crate::targets::set_aims(s, &crate::targets::aims_of(n));
            if n.ai.rng != from {
                s.ai.rng = n.ai.rng;
            }
            self.ai.aimed.insert(id);
        }
    }

    /// Орудия согласившегося на просьбу — на врага просящего ([`World::help_aims`]).
    pub(crate) fn help_guns(&mut self, h: help::Helper) {
        let (Some(x), Some(t)) = (self.ships.get(&h.ship), self.ships.get(&h.target)) else {
            return;
        };
        let aims = self.help_aims(x, t);
        if let Some(x) = self.ships.get_mut(&h.ship) {
            crate::targets::point_guns(x, &aims);
        }
    }

    /// Выброшенное при перегрузе вне решения ИИ (начало суток звезды, подбор на шаге, скрипт): летит по общему правилу
    /// ([`World::let_fly`]), счётчик номеров.
    pub(crate) fn overload_out(&mut self, owner: ShipId, x: &overload::Overload) {
        // Номера уже в корабле ([`overload::Overload::apply`]) — каждый запишет заново его вылет.
        if let Some(s) = self.ships.get_mut(&owner) {
            for (i, _) in &x.thrown {
                if let Some(k) = s.ai.dropped.iter().rposition(|d| *d == i.id) {
                    s.ai.dropped.remove(k);
                }
            }
        }
        apply_overload(self, owner, x);
    }

    /// Предмет `item` (в нём — точка назначения) полетел из точки `from`:
    /// ближайшие шаги суток звезды ставят его в точку выброса и ведут до цели ([`crate::combat::Fight::script_items_step`]).
    /// До них он лежит в «летящих» и попадает в сохранение; целью и добычей он станет, только встав в звезду.
    pub(crate) fn let_fly(&mut self, star: StarId, item: crate::aidata::AiItem, from: (f64, f64)) {
        let look = crate::look::SpaceItem {
            x: from.0,
            y: from.1,
            ..thrown_look(&item, self.ai.space_gear.get(&item.id))
        };
        self.fly_as(star, item, look);
    }

    /// То же, когда вид предмета (с точкой выброса в нём) уже есть.
    pub(crate) fn fly_as(
        &mut self,
        star: StarId,
        item: crate::aidata::AiItem,
        look: crate::look::SpaceItem,
    ) {
        if let Some(st) = self.stars.get_mut(&star) {
            st.ai.flying.push(item);
            self.ai.script_landing.entry(star).or_default().push(look);
        }
    }

    /// Предмет `id` вынут из космоса: если он ещё летел, шаги суток не поставят его в звезду второй раз.
    pub(crate) fn stop_flight(&mut self, id: u32) {
        for st in self.stars.values_mut() {
            st.ai.flying.retain(|x| x.id != id);
        }
        for v in self.ai.script_landing.values_mut() {
            v.retain(|x| x.id != id);
        }
    }

    /// Выпавшее вне суток звезды (гибель от кода скрипта): летит её следующие сутки.
    pub(crate) fn launch_drops(&mut self, star: StarId, drops: Vec<crate::death::Dropped>) {
        for d in drops.into_iter().filter(|d| !d.gone) {
            if let Some(g) = &d.gear {
                self.packed_master(g, 0);
                self.ai.space_gear.insert(g.id, g.clone());
            }
            let it = d.item;
            let item = crate::aidata::AiItem {
                id: it.id,
                kind: it.kind,
                x: d.to.0,
                y: d.to.1,
                size: it.size,
                price: d.price,
                count: it.count,
            };
            let look = crate::look::SpaceItem {
                x: d.from.0,
                y: d.from.1,
                ..it
            };
            self.fly_as(star, item, look);
        }
    }

    /// Летящие звезды `star`, прошедшие `which`, — в её предметы в точку назначения. В конце суток звезды ложится всё, что
    /// ещё летит, кроме того, чья точка выброса известна: оно в
    /// [`crate::aidata::AiWorld::script_landing`] и летит по шагам. Вид предмета собирается здесь же: список того, что долетит, вне мира терялся при загрузке и
    /// при повторе суток, и предмет летел вечно.
    pub(crate) fn land_flying(&mut self, star: StarId, which: impl Fn(u32) -> bool) {
        let scripted = self.ai.script_landing.get(&star);
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        let lands = |i: &crate::aidata::AiItem| {
            which(i.id) && !scripted.is_some_and(|v| v.iter().any(|s| s.id == i.id))
        };
        for f in st.ai.flying.extract_if(.., |i| lands(i)) {
            let look = thrown_look(&f, self.ai.space_gear.get(&f.id));
            st.ai.items.push(f);
            st.items.push(look);
        }
    }
}

/// Вид выброшенного предмета в космосе; `g` — его полная запись.
fn thrown_look(
    i: &crate::aidata::AiItem,
    g: Option<&crate::model::GearItem>,
) -> crate::look::SpaceItem {
    crate::look::SpaceItem {
        id: i.id,
        kind: i.kind,
        x: i.x,
        y: i.y,
        size: i.size,
        owner: g.map_or(0, |g| g.owner),
        count: i.count,
        // Стопка: «россыпь», серия и блок — для контейнера в космосе.
        flag: g.is_some_and(|g| g.scatter),
        dom_series: g.map_or(0, |g| g.dom_series),
        config_name: g.map(|g| g.name.clone()).unwrap_or_default(),
        ..Default::default()
    }
}

/// Выброшенное при перегрузе (`overload`) корабля `owner` — в летящие звезды; счётчик номеров.
/// Каждому перед постановкой в летящие — 45, если был надет, и 33; прочие, ещё не
/// выброшенные, в это время на корабле ([`put_aboard`]). В «недавно выброшенные» корабля номер идёт, когда вещь полетела:
/// отменённый событием выброс туда не попадает.
/// Итог — вещи, которые не полетели: их судьбу решил код (уничтожил, оставил у скрипта, забрал).
fn apply_overload(world: &mut World, owner: ShipId, x: &overload::Overload) -> Vec<u32> {
    let mut stopped = Vec::new();
    let from = ship_point(world, owner);
    world.ai.next_item_id = world.ai.next_item_id.max(x.next_id);
    for &(from, to) in &x.splits {
        world.split_script_link(from, to);
    }
    let items: Vec<_> = x.thrown.iter().map(|(i, g)| (i, g.as_ref())).collect();
    let mut aboard = put_aboard(world, owner, &items, &x.taken_off).into_iter();
    for (i, g) in &x.thrown {
        if aboard.next() == Some(true) && !take_aboard(world, owner, i, g.is_some()) {
            // Код чужого выброса уже забрал эту вещь с корабля.
            stopped.push(i.id);
            continue;
        }
        if let Some(g) = g
            && x.taken_off.contains(&i.id)
        {
            world.equip_event(g, false);
        }
        let (mut i, mut g) = (i.clone(), g.clone());
        if world.flying_cancelled(owner, &mut i, g.as_mut()) {
            stopped.push(i.id);
            continue;
        }
        if let Some(g) = g {
            world.packed_master(&g, 0);
            world.ai.space_gear.insert(i.id, g);
        }
        remember_drop(world, owner, i.id, &x.dropped);
        world.let_fly(x.star, i, from);
    }
    stopped
}

/// Точка корабля — отсюда вылетает выброшенное.
fn ship_point(world: &World, id: ShipId) -> (f64, f64) {
    world.ships.get(&id).map_or((0.0, 0.0), |s| (s.x, s.y))
}

/// Помнит ли корабль свой выброс в «недавно выброшенных»: игрок и доминатор с узлами — нет.
pub(crate) fn remembers_drops(s: &Ship) -> bool {
    !(s.human || s.player.is_some() || s.look.label == LABEL_DOMINATOR && s.ai.nodes > 0)
}

/// Вещь `id` полетела: корабль `owner` помнит её ([`remembers_drops`]), если так решено (`decided` — его «недавно
/// выброшенные» после решения).
fn remember_drop(world: &mut World, owner: ShipId, id: u32, decided: &[u32]) {
    if let Some(s) = world.ships.get_mut(&owner)
        && remembers_drops(s)
        && decided.contains(&id)
    {
        s.ai.dropped.push(id);
    }
}

/// Решение вынуло всё выбрасываемое сразу, а игра — по одному: код вещи,
/// чей черёд ещё не настал, слышит 33 о предыдущих с корабля. Пока идут события выброса, вещи `items` возвращаются
/// кораблю `owner` (надетые — `worn`); перед своим выбросом каждую снова вынимает [`take_aboard`]. Итог — кого вернули:
/// без кодов событий — никого, часть разделённой стопки — тоже нет.
fn put_aboard(
    world: &mut World,
    owner: ShipId,
    items: &[(&crate::aidata::AiItem, Option<&GearItem>)],
    worn: &[u32],
) -> Vec<bool> {
    if !world.act_ready() {
        return Vec::new();
    }
    let Some(s) = world.ships.get_mut(&owner) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, g) in items {
        let Some(g) = g else {
            let c = &mut s.ai.cargo[usize::from(i.kind)];
            c.count += i.size.max(0) as u32;
            c.cost = c.cost.wrapping_add(i.price);
            s.gear.cargo += i.size.max(0) as u32;
            out.push(true);
            continue;
        };
        let gear = &mut *s.gear;
        let part = crate::countables::is_stack(g.kind)
            && (gear.equipment.iter()).any(|x| x.kind == g.kind && x.name == g.name);
        out.push(!part);
        if part {
            continue;
        }
        let list = if crate::shipcmd::ARTIFACTS.contains(&g.kind) {
            &mut gear.artifacts
        } else {
            &mut gear.equipment
        };
        list.push(GearItem {
            installed: worn.contains(&g.id),
            ..(*g).clone()
        });
    }
    out
}

/// Черёд вещи `i` вылететь: снова вынуть её из корабля ([`put_aboard`]). `false` — на корабле её уже нет.
fn take_aboard(world: &mut World, owner: ShipId, i: &crate::aidata::AiItem, gear: bool) -> bool {
    let Some(s) = world.ships.get_mut(&owner) else {
        return true;
    };
    if gear {
        let g = &mut *s.gear;
        return [&mut g.equipment, &mut g.artifacts]
            .into_iter()
            .any(|list| match list.iter().position(|x| x.id == i.id) {
                Some(k) => {
                    list.remove(k);
                    true
                }
                None => false,
            });
    }
    let n = i.size.max(0) as u32;
    let c = &mut s.ai.cargo[usize::from(i.kind)];
    if c.count < n {
        return false;
    }
    c.count -= n;
    c.cost = c.cost.wrapping_sub(i.price);
    s.gear.cargo = s.gear.cargo.saturating_sub(n);
    true
}

/// Дела с миром посреди записи итогов звезды: приказы, уже выданные сегодня (`orders`), в корабли ещё не легли, а
/// смотреть надо на них. На время `f` они стоят в
/// кораблях; снятый в `f` приказ пропадает и из `orders`, прочие
/// возвращаются как были.
fn with_given<R>(
    world: &mut World,
    orders: &mut Vec<(ShipId, Order)>,
    f: impl FnOnce(&mut World) -> R,
) -> R {
    let mut held: Vec<(ShipId, Order, Order)> = Vec::new();
    for &(id, given) in orders.iter().rev() {
        if held.iter().all(|h| h.0 != id)
            && let Some(s) = world.ships.get_mut(&id)
        {
            held.push((id, given, std::mem::replace(&mut s.order, given)));
        }
    }
    let out = f(world);
    for (id, given, was) in held {
        match world.ships.get_mut(&id) {
            Some(s) if s.order == given => s.order = was,
            _ => orders.retain(|x| x.0 != id),
        }
    }
    out
}

/// Удача вымогательства, деньгами или грузом. У рейнджера и транспорта снимается
/// «похищен кланом», вымогатель владельца 7 получает пиратские очки; с цели-пирата — ничего. Между NPC здесь же
/// перемирие: отношения, цели орудий, напарники сторон, следование цели за вымогателем (её
/// сутки заново); враг и давление набега вымогателя — уже из его решения. С игроком перемирие заключает вызывающий.
fn extortion_paid(world: &mut World, x: &extort::Extortion) {
    let rates = &world.rules.balance.extortion_rates;
    // Игрок — рейнджер: метка его корабля другая.
    let points = match (world.ships.get(&x.target))
        .map(|t| t.player.map_or(t.look.label, |_| LABEL_RANGER))
    {
        Some(LABEL_RANGER) => rates.ranger_points,
        Some(LABEL_TRANSPORT) => rates.trader_points,
        _ => 0,
    };
    if points > 0 {
        if let Some(t) = world.ships.get_mut(&x.target) {
            t.ai.kidnapped = false;
        }
        if let Some(a) = world.ships.get_mut(&x.extorter)
            && a.owner == OWNER_PIRATES
        {
            world.rules.balance.rank.add_pirate_points(a, points);
        }
    }
    let npc = |id: ShipId| world.ships.get(&id).is_some_and(|s| s.player.is_none());
    if npc(x.extorter) && npc(x.target) {
        let own = world
            .ships
            .get(&x.extorter)
            .map(|a| (a.ai.enemy, a.ai.pressure));
        world.make_truce(x.extorter, x.target);
        if let (Some(own), Some(a)) = (own, world.ships.get_mut(&x.extorter)) {
            (a.ai.enemy, a.ai.pressure) = own;
        }
    }
}

/// Груз, отданный целью вымогателю: вылетает по одному ([`put_aboard`]), ложится в летящие звезды; цель помнит только
/// вылетевшее.
fn extorted_goods(world: &mut World, x: &extort::Extortion) {
    let goods: Vec<_> = x.items.iter().map(|i| (i, None)).collect();
    let from = ship_point(world, x.target);
    let mut aboard = put_aboard(world, x.target, &goods, &[]).into_iter();
    let mut kept = Vec::new();
    for i in &x.items {
        let mut now = i.clone();
        if (aboard.next() != Some(true) || take_aboard(world, x.target, i, false))
            && !world.flying_cancelled(x.target, &mut now, None)
        {
            kept.push(now);
        }
    }
    for i in &kept {
        remember_drop(world, x.target, i.id, &x.after.dropped);
    }
    for i in kept {
        world.let_fly(x.star, i, from);
    }
    if let Some(last) = x.items.last() {
        world.ai.next_item_id = world.ai.next_item_id.max(last.id.wrapping_add(1));
    }
}

/// Итог попытки в мир. `truce` — «перемирие» вымогателя-NPC до согласия: его решение уже записано целиком, а груз
/// вылетает раньше перемирия.
fn apply_extortion(
    world: &mut World,
    x: &extort::Extortion,
    truce: Option<ShipId>,
    orders: &mut Vec<(ShipId, Order)>,
) {
    let extorter_pos = world.ships.get(&x.extorter).map(|e| e.list_pos);
    // Активность вымогателя, разобранная в повторе его суток, второй раз не прибавляется.
    let activity = world.ships.get(&x.extorter).map(|a| a.ai.activity);
    // Задетая цель рейнджера-вымогателя (`U < 0,05`) — обида, как на требование игрока: до врага и
    // до ответа.
    if x.offended {
        world.offend(x.extorter, x.target);
    }
    if let Some(t) = world.ships.get_mut(&x.target) {
        t.ai.rng = x.after.rng;
        t.ai.money = x.after.money;
        // Отдача груза вымогателю пересчитывает скорость цели — с выходом после суточной
        // прибавки, только если цель уже сходила. Иначе её общая часть
        // суток ещё впереди и пересчитает скорость с выходом сейва N. Перемирие (и за деньги) — только если цель следовала за вымогателем: её сутки идут
        // заново внутри перемирия, пересчёт — после них.
        if (t.gear.cargo != x.after.weight && extorter_pos.is_none_or(|p| t.list_pos > p))
            || (x.paid && x.followed)
        {
            crate::ship_talk::recalc_speed(t);
        }
        t.ai.cargo = x.after.cargo;
        t.gear.cargo = x.after.weight;
    }
    // Отдача груза: выброс, потом перемирие. Пока груз вылетает, NPC — враги
    // друг другу: цель без врага получила вымогателя («Ответ цели» (2)), а он требует только с врага; его «перемирие» —
    // прежнее, `truce`.
    if let Some(truce) = truce.filter(|_| x.paid && !x.items.is_empty()) {
        if x.after.enemy == 0
            && let Some(t) = world.ships.get_mut(&x.target)
        {
            t.ai.enemy = x.extorter;
        }
        let settled = world.ships.get_mut(&x.extorter).map(|a| {
            let settled = (a.ai.enemy, a.ai.truce);
            (a.ai.enemy, a.ai.truce) = (x.target, truce);
            settled
        });
        extorted_goods(world, x);
        if let (Some(settled), Some(a)) = (settled, world.ships.get_mut(&x.extorter)) {
            (a.ai.enemy, a.ai.truce) = settled;
        }
    } else {
        extorted_goods(world, x);
    }
    if let Some(t) = world.ships.get_mut(&x.target) {
        t.ai.enemy = x.after.enemy;
        if x.paid {
            crate::targets::drop_aims_at(t, x.extorter);
        }
        // Рейнджер, заплативший или отдавший груз, — торговая активность +4.
        if x.paid && (t.look.label == LABEL_RANGER || t.player.is_some()) {
            crate::rank::add_activity(t, crate::rank::TRADER, world.rules.balance.conduct.victim);
        }
    }
    if x.paid {
        if let Some(a) = world.ships.get_mut(&x.extorter) {
            crate::targets::drop_aims_at(a, x.target);
        }
        with_given(world, orders, |w| extortion_paid(w, x));
    }
    // Вымогателю-рейнджеру — пиратская активность.
    if x.act > 0
        && let Some(a) = world.ships.get_mut(&x.extorter)
    {
        crate::rank::add_activity(a, crate::rank::PIRATE, x.act);
    }
    if x.counted
        && let (Some(was), Some(a)) = (activity, world.ships.get_mut(&x.extorter))
    {
        a.ai.activity = was;
    }
    // Вымогатель-рейнджер получил выкуп от транспорта или рейнджера — штраф репутации.
    let is_ranger = |id: ShipId| {
        world
            .ships
            .get(&id)
            .is_some_and(|s| s.look.label == LABEL_RANGER || s.player.is_some())
    };
    let victim_ok = world
        .ships
        .get(&x.target)
        .is_some_and(|t| t.look.label == LABEL_TRANSPORT || is_ranger(t.id));
    if x.paid && is_ranger(x.extorter) && victim_ok {
        world.extortion_relations(x.extorter, x.target);
    }
}

/// Срок тюрьмы рейнджера и пирата, оставшегося под управлением скрипта, — после суток скрипта.
fn script_term(world: &mut World, id: ShipId) {
    let mut patch = Patch::default();
    if let Some(s) = world.ships.get(&id) {
        stay::script_prison(&View::light(world), s, &mut patch);
    }
    if let Some(s) = world.ships.get_mut(&id) {
        s.ai.prison = patch.prison.unwrap_or(s.ai.prison);
        s.ai.standing = patch.standing.unwrap_or(s.ai.standing);
    }
}

impl AiBrain {
    /// Решения кораблей звезды. `scripts` — вместе с сутками скриптов её кораблей, приказы тогда ложатся в мир по ходу
    /// прохода; возвращаются ещё не выданные.
    fn decide_in_order(
        &mut self,
        world: &mut World,
        star: StarId,
        ordered: bool,
        scripts: bool,
    ) -> Vec<(ShipId, Order)> {
        if self.day0.is_none() {
            self.day0 = Some(world.day);
        }
        // Сутки ИИ по `ShipFreeFlight` (`World::free_flights`): только названные корабли, без дел звезды.
        let only = world.ai.decide_only.clone();
        #[cfg(feature = "starstats")]
        crate::starstats::record(world, star, |c| {
            if only.is_none() {
                c.full += 1;
            } else {
                c.partial += 1;
                if !world.ai.free_flight.is_empty() {
                    c.immediate += 1;
                }
            }
        });
        // Сутки заново на планете и у станции: разбор активности рейнджера — до его дел там; в космосе — после «боя рядом» (`careers_turn`).
        let today = i32::try_from(world.day).unwrap_or(i32::MAX);
        for &id in only.iter().flatten().filter(|_| !self.released) {
            if world.ships.get(&id).is_some_and(|s| {
                s.star == star
                    && s.look.label == LABEL_RANGER
                    && is_ai_ship(s)
                    && s.ai.last_day >= today
                    && (s.planet.is_some() || s.docked.is_some())
            }) {
                world.career_analysis(id);
            }
        }
        if only.is_none() {
            world.npc_ceremonies(star);
            world.drones_return(star);
            world.drones_common_day(star);
            // Список своих выброшенных предметов (`ai.dropped`) у корабля, который на начало суток на планете, у станции
            // или в гипере, к следующему сейву пуст (обе партии: 65 из 65; в космосе — сохраняется, 285 из 285).
            for &id in world.ships.ids_in(star).iter() {
                let s = &world.ships[&id];
                if (s.planet.is_some() || s.docked.is_some() || s.hyper) && !s.ai.dropped.is_empty()
                {
                    world.ships.get_mut(&id).unwrap().ai.dropped.clear();
                }
            }
        }
        let mut turns: Vec<(u32, ShipId)> = (world.ships.in_star(star))
            .map(|s| (s.list_pos, s.id))
            .collect();
        turns.sort_unstable_by(|a, b| b.cmp(a));
        let turns: Vec<ShipId> = turns.into_iter().map(|t| t.1).collect();
        // Передача малых списков в пул дороже самого расчёта.
        let ready = only.is_none().then(|| self.pending.remove(&star)).flatten();
        let mut pass = Pass {
            star,
            ordered,
            ready,
            last: false,
            scripted: false,
            handled: Default::default(),
            orders: Vec::new(),
            leaving: Vec::new(),
            only,
        };
        let full = pass.only.is_none();
        let mut rest = turns.as_slice();
        while !pass.last {
            // Игрок партии проходит свои сутки на своём месте списка — тоже отдельным отрезком.
            // Пока партия пуста, игроки — корабли людей сейва: на их месте корабли звезды «увидены».
            let hero = |w: &World, id| {
                full && (w.has_player_day(id)
                    || w.players.is_empty() && w.ships.get(&id).is_some_and(|s| s.human))
            };
            // Дрон решает на своём месте списка: приказ хозяина, стоящего в списке раньше, — ещё
            // вчерашний.
            let drone = |w: &World, id| full && w.ships.get(&id).is_some_and(open_drone);
            // Босс в гипере проходит сутки на своём месте: Келлер выбирает миссию по состоянию мира этого места.
            let away = |w: &World, id| full && boss_in_hyper(w, id);
            // Ремонт, переодевание и уничтожение товара при такте могут выдать номер
            // или изменить магазин. Коды самого магазина в цепочку корабля не входят.
            let events = scripts && world.act_ready();
            let with_events = |id| {
                use crate::scripts::events::ON_ITEM_DESTROY;
                let Some(s) = world.ships.get(&id).filter(|s| s.star == star) else {
                    return false;
                };
                world.act_any_on(s)
                    || ordered
                        && world.station_due(s)
                        && s.shop.iter().any(|it| {
                            world.item_takes(it.kind, &it.name, it.id, ON_ITEM_DESTROY, 0)
                        })
            };
            let k = (rest.iter())
                .position(|&id| {
                    hero(world, id)
                        || (events && with_events(id))
                        || drone(world, id)
                        || away(world, id)
                        || (scripts && world.script_turn_of(star, id).is_some())
                })
                .unwrap_or(rest.len());
            pass.last = k == rest.len();
            self.decide_run(world, &mut pass, &rest[..k]);
            if let Some(&id) = rest.get(k) {
                if hero(world, id) {
                    if scripts {
                        pass.flush(world);
                    }
                    world.player_turn(id);
                    // Последний шаг его суток — пересчёт силы.
                    self.decide_run(world, &mut pass, &[id]);
                } else if scripts && world.script_turn_of(star, id).is_some() {
                    self.scripted_turn(world, &mut pass, id);
                } else if away(world, id) {
                    self.hyper_boss_day(world, id);
                } else {
                    // На обеих границах отрезка следующий View должен видеть сегодняшние
                    // приказы. Отдельный вызов decide_star возвращает их как прежде.
                    let event_turn = scripts && !drone(world, id);
                    if event_turn {
                        pass.flush(world);
                    }
                    self.decide_run(world, &mut pass, &[id]);
                    let is_drone = drone(world, id);
                    if event_turn || is_drone {
                        pass.flush(world);
                    }
                    if is_drone {
                        world.drone_day(id);
                    }
                }
                rest = &rest[k + 1..];
            }
        }
        if let Some(plan) = pass.ready.take() {
            plan.finish(&mut self.star_stats);
        }
        pass.leave_groups(world);
        self.after_turns(world, (star, scripts), pass.only, pass.orders)
    }

    /// Сутки босса `id` в гипере на его месте списка: общая часть — дроид и утечка бака, —
    /// затем ремонт и заправка, у Келлера — выбор миссии со своими тягами. Остальное — в хвосте прохода ([`Self::after_turns`]).
    fn hyper_boss_day(&mut self, world: &mut World, id: ShipId) {
        let day = i32::try_from(world.day).unwrap_or(i32::MAX);
        if world.ships[&id].ai.last_day < day {
            hyper_health(world, &[id]);
            hyper_common(world, &[id]);
            world.ships.get_mut(&id).expect("есть").ai.last_day = day;
        }
        dominator::service_boss(world, id);
        if keller::keller_id(world) != Some(id) {
            return;
        }
        let turn = {
            let mut v = View::new(world);
            v.tech = self.tech.max(1);
            keller_hyper_decision(&v, id)
        };
        #[cfg(feature = "starstats")]
        if let Some((_, _, target)) = turn {
            crate::starstats::record(world, world.ships[&id].star, |c| {
                c.hyper += 1;
                c.mission += u64::from(target.is_some());
            });
        }
        apply_keller_hyper(world, turn);
    }

    /// Сутки корабля `id` под скриптом: заправка скрипта; у «обычного ИИ» —
    /// решения, затем сутки скрипта; под управлением скрипта — общая часть и сутки скрипта, решения идут, только если
    /// код снял привязку, иначе — срок тюрьмы. Босс под управлением — сутки скрипта, своя логика и, если код перевёл его
    /// в «обычный ИИ», сутки скрипта ещё раз.
    fn scripted_turn(&mut self, world: &mut World, pass: &mut Pass, id: ShipId) {
        let star = pass.star;
        pass.flush(world);
        let day = i32::try_from(world.day).unwrap_or(i32::MAX);
        if world.ships[&id].ai.last_day < day {
            world.script_refuel(id);
        }
        let held = world.script_holds(id);
        let boss = held && world.ai.bosses.contains(&id);
        // И в гипере: код идёт, не действуют только приказы состояния.
        if boss {
            world.script_ship_day(star, id, false);
        }
        pass.scripted = !boss;
        self.decide_run(world, pass, &[id]);
        pass.scripted = false;
        pass.flush(world);
        if boss_in_hyper(world, id) {
            self.hyper_boss_day(world, id);
        }
        if !held && world.ships.get(&id).is_some_and(open_drone) {
            world.drone_day(id);
        }
        if boss {
            if !world.script_holds(id) {
                world.script_ship_day(star, id, true);
            }
            return;
        }
        if held {
            self.held_day(world, star, id);
        } else {
            self.free_script_day(world, star, id);
        }
    }

    /// Сутки скрипта у корабля `id` в состоянии «обычный ИИ» — после его решений и ещё раз за каждый
    /// повтор суток внутри хода.
    /// Решение движка: код повтора идёт после всего хода, а не посреди него.
    fn free_script_day(&mut self, world: &mut World, star: StarId, id: ShipId) {
        let was = self.repeated.len();
        self.repeated.retain(|&k| k != id);
        for _ in self.repeated.len()..=was {
            world.script_ship_day(star, id, true);
        }
    }

    /// Сутки скрипта у корабля `id` под управлением скрипта — вместо решений: общая часть уже прошла. Код снял привязку —
    /// в те же сутки обычные сутки вида, иначе — срок тюрьмы.
    fn held_day(&mut self, world: &mut World, star: StarId, id: ShipId) {
        world.script_ship_day(star, id, true);
        if world.script_bound_to(id) {
            script_term(world, id);
            return;
        }
        let Some(s) = world.ships.get(&id).filter(|s| s.star == star) else {
            return;
        };
        // Отпущен кодом состояния: обычные сутки вида сразу. Цели орудий — в его решении.
        world.script_aimed.remove(&id);
        if s.ai.drone.is_some() {
            if !s.hyper {
                world.drone_day(id);
            }
            return;
        }
        if s.is_station() {
            // Общая часть её суток уже прошла.
            if world.station_due(s) {
                world.station_own_turn(id, None, true);
            }
            return;
        }
        let only = world.ai.decide_only.replace(vec![id]);
        self.released = true;
        let orders = self.decide_in_order(world, star, false, false);
        self.released = false;
        world.ai.decide_only = only;
        for (id, order) in orders {
            world.give_order(id, order);
        }
    }

    /// Сутки заново у кораблей `again` звезды: у свободных — решения; у
    /// корабля под управлением скрипта — страх и «бой рядом», а вместо дерева — сутки скрипта (`scripts`), у «обычного
    /// ИИ» — решения и за ними сутки скрипта, у босса — сутки скрипта перед своей логикой, как в
    /// [`AiBrain::scripted_turn`]. Возвращает ещё не выданные приказы.
    pub(crate) fn repeat_days(
        &mut self,
        world: &mut World,
        star: StarId,
        again: &[ShipId],
        scripts: bool,
    ) -> Vec<(ShipId, Order)> {
        let (held, free): (Vec<ShipId>, Vec<ShipId>) = (again.iter())
            .filter(|&&k| scripts && world.script_turn_of(star, k).is_some())
            .partition(|&&k| world.script_holds(k));
        let (bosses, held): (Vec<ShipId>, Vec<ShipId>) =
            (held.into_iter()).partition(|k| world.ai.bosses.contains(k));
        for &k in &bosses {
            world.script_ship_day(star, k, false);
        }
        let only = world.ai.decide_only.replace(again.to_vec());
        let was = std::mem::replace(&mut self.repeat, scripts);
        let mut orders = self.decide_star(world, star);
        self.repeat = was;
        world.ai.decide_only = only;
        if !(bosses.is_empty() && held.is_empty() && free.is_empty()) {
            // Приказы решивших код скрипта уже видит.
            for (id, order) in orders.drain(..) {
                world.give_order(id, order);
            }
        }
        for k in held {
            self.held_day(world, star, k);
        }
        for k in free {
            self.free_script_day(world, star, k);
        }
        for k in bosses {
            if !world.script_holds(k) {
                world.script_ship_day(star, k, true);
            }
        }
        orders
    }

    /// Отрезок прохода: решения кораблей `ids` по порядку, затем их итоги в мир.
    fn decide_run(&mut self, world: &mut World, pass: &mut Pass, ids: &[ShipId]) {
        let Pass {
            star,
            ordered,
            last,
            scripted,
            ref only,
            ref mut ready,
            ref mut handled,
            ref mut orders,
            ref mut leaving,
        } = *pass;
        let log_it = self.day0 == Some(world.day);
        let mut outcomes: Vec<(ShipId, Outcome, bool)> = Vec::new();
        let mut stations = std::collections::VecDeque::new();
        // Места игроков среди решений звезды: сутки игрока кончаются пересчётом силы.
        let mut hero_days = std::collections::VecDeque::new();
        // Цели орудий не проходящих решение: место среди решений, корабль, генератор до тяг, корабль с целями.
        let mut guns = std::collections::VecDeque::new();
        {
            let mut v = View::new(world);
            v.tech = self.tech.max(1);
            v.buy_bind = self.buy_bind.clone();
            v.offer_sets = !self.no_shop;
            v.invasions = !self.no_galaxy && only.is_none();
            if let Some(p) = ready.as_mut() {
                p.recheck();
            }
            #[cfg(feature = "rngtrace")]
            let ctx_star = crate::ai::rng::trace::ctx_now();
            for &id in ids {
                #[cfg(feature = "rngtrace")]
                crate::ai::rng::trace::ctx(1_000_000 + id);
                if only.as_ref().is_some_and(|o| !o.contains(&id)) {
                    continue;
                }
                if only.is_none() && (world.ships.get(&id)).is_some_and(|s| world.is_player_ship(s))
                {
                    v.player_measures(id);
                    hero_days.push_back((outcomes.len(), id));
                }
                // Код скрипта между отрезками мог убрать корабль или перенести его в другую звезду.
                let Some(s) = v.ship(id).filter(|s| s.star == star) else {
                    continue;
                };
                if ordered && world.station_due(s) {
                    #[cfg(feature = "rngtrace")]
                    crate::ai::rng::trace::ctx(51_000 + star);
                    let turn = World::preview_station(&mut v, id);
                    stations.push_back((outcomes.len(), id, turn));
                    continue;
                }
                let script_only = !self.released && !takes_turn(&v, s);
                // Сутки заново под управлением скрипта: дерева нет, прочее повторяется ([`AiBrain::repeat_days`]).
                let again = self.repeat
                    && script_only
                    && world.script_turn_of(star, id).is_some()
                    && world.script_holds(id);
                if self.released
                    && (!has_common_day(s) || crate::dom_program::program_on(s) == Some(11))
                {
                    continue;
                }
                if script_only
                    && (!has_common_day(s)
                        || crate::dom_program::program_on(s) == Some(11)
                        || (!again && s.ai.last_day >= i32::try_from(v.w.day).unwrap_or(i32::MAX)))
                {
                    let from = s.ai.rng;
                    // Кораблю под управлением скрипта цели ставит скрипт.
                    if only.is_none()
                        && !(scripted && world.script_holds(id))
                        && let Some(n) = aim_in_place(&v, s)
                    {
                        guns.push_back((outcomes.len(), id, from, n.clone()));
                        v.put(n);
                    }
                    continue;
                }
                let mut start = ready
                    .as_mut()
                    .and_then(|p| p.take(&v, s, &mut self.star_stats))
                    .unwrap_or_else(|| opening(&v, s.clone()));
                start.patch.script_only = script_only;
                start.patch.script_turn = scripted || again;
                start.patch.released = self.released;
                let (s, mut o) = decide_ship(&mut v, start);
                if let Some(x) = &o.patch.invasion {
                    v.apply_invasion(x);
                }
                escort_seeds(&mut v, &mut o.patch);
                for x in o.patch.extortions.iter().filter(|x| !x.applied) {
                    v.apply_extortion(x);
                }
                for &(t, _) in o.patch.slights.iter().filter(|x| !x.1) {
                    v.apply_slight(t, id);
                }
                for h in &o.patch.helpers {
                    v.apply_help(h);
                }
                for h in &o.patch.alerted {
                    if let Some(mut x) = v.ship(h.ship).cloned() {
                        x.ai.enemy = h.target;
                        v.put(x);
                    }
                }
                if o.patch.leave_group {
                    v.left_group.push(id);
                }
                // Стал выдающимся — прогресс этой карьеры у прочих вдвое меньше: разбор
                // ходящих позже видит уже его.
                for k in o.patch.careers.iter().flat_map(|c| &c.became) {
                    for r in world.others_in_career(id) {
                        if let Some(mut x) = v.ship(r).filter(|x| x.ai.advance[k.0] > 0).cloned() {
                            x.ai.advance[k.0] = world.faded_advance(x.ai.advance[k.0]);
                            v.put(x);
                        }
                    }
                }

                if let Some(pid) = o.patch.arrest {
                    v.apply_arrest(&s, pid);
                }
                for &(x, sum, days) in &o.patch.recruits {
                    v.apply_recruit(id, x, sum, days);
                }
                // Выкуп оклика за сутки не занимает.
                let calls = o.patch.hails.iter().filter(|h| h.resets_counter());
                v.hailed.extend(calls.map(|h| h.to));
                for h in &o.patch.hails {
                    v.apply_demand(h);
                }
                // Раскрытие серии маскировки видно решающим позже в этой звезде.
                for &(p, c) in &o.patch.reveals {
                    if let Some(mut x) = v.ship(p).cloned() {
                        x.ai.chameleon_revealed[usize::from(c)] = true;
                        v.put(x);
                    }
                }
                if let Some(t) = &o.patch.trade {
                    match t.station {
                        Some(st) => {
                            if let Some(mut x) = v.ship(st).cloned()
                                && let Some(m) = &mut x.market
                            {
                                for (m, d) in m.iter_mut().zip(t.stock) {
                                    m.count += d;
                                }
                                v.put(x);
                            }
                        }
                        None => v.add_stock(t.planet, &t.stock),
                    }
                }
                if let Some(set) = o.patch.offers.last() {
                    v.set_rngs(set);
                }
                if let Some(b) = &o.patch.bought {
                    v.set_item_counter(b.next_item_id);
                    v.take_shop(&b.taken);
                }
                if let Some(x) = &o.patch.overload {
                    v.apply_overload(x);
                }
                if let Some(p) = &o.patch.progress {
                    v.set_item_counter(v.next_item_id().max(p.next_item_id));
                    if let Some(g) = p.galaxy_rng {
                        v.set_galaxy_rng(g);
                    }
                }
                let had_order = s.order.kind != OrderKind::None;
                let mut n = s;
                progress::remember_turn_start(&v, &mut n, &o.patch);
                if let Some(ord) = apply_outcome_with(&v.w.rules.balance, &mut n, &o) {
                    n.order = ord.keeping_point(&n.order);
                }
                if progress::decision_recalculates(&o.patch) {
                    n.ai.measures = Some(v.measure(&n));
                }
                let serviced = o.patch.serviced
                    && dominator::boss_series(v.w, id)
                        .is_some_and(|series| dominator::service(v.w, &mut n, series));
                if serviced {
                    n.ai.measures = Some(v.measure(&n));
                }
                v.put(n);
                outcomes.push((id, o, had_order));
            }
            #[cfg(feature = "rngtrace")]
            crate::ai::rng::trace::ctx(ctx_star);
            // Корабль с обработчиком решает отдельно. Номера уже есть в его плане
            // (например, выброшенный груз), а в мир он попадёт после события ремонта.
            // У станции собственная проверка номера при применении плана.
            if stations.is_empty() && !outcomes.is_empty() && world.act_ready() {
                let next = v.next_item_id();
                world.ai.next_item_id = world.ai.next_item_id.max(next);
            }
        }
        handled.extend(outcomes.iter().map(|(id, _, _)| *id));
        if only.is_none() && last {
            world.other_ship_effects(star, handled);
        }
        // Надел и снял у кораблей ИИ — по записи раскладок и разнице до и после итога решения.
        let act = world.act_ready();
        for (index, (id, mut o, had_order)) in outcomes.into_iter().enumerate() {
            while hero_days.front().is_some_and(|h| h.0 == index) {
                let (_, hero) = hero_days.pop_front().unwrap();
                world.refresh_ship_measures(hero);
            }
            while guns.front().is_some_and(|g| g.0 == index) {
                let (_, id, from, n) = guns.pop_front().unwrap();
                world.put_aims(id, from, &n);
            }
            // Место станции задаёт число обычных решений перед ней. Несколько станций
            // подряд применяются в том же порядке, в каком вычислены.
            while stations.front().is_some_and(|s| s.0 == index) {
                let (_, station, plan) = stations.pop_front().unwrap();
                world.apply_station_turn(station, plan);
            }
            let before = if act {
                world.ships.get(&id).cloned()
            } else {
                None
            };
            // Ремонт дроидом — событие 14 кораблю: итог — прибавка, ≤ 0 — прочность не растёт.
            // Решение движка: событие идёт при записи итога решения, дерево решений видело прибавку без него.
            if let (Some(add), Some(hp)) = (o.patch.droid_add, o.patch.hull_hp) {
                let none = mv_script::Value::Dword(0);
                let r = world.ship_event(
                    id,
                    crate::scripts::events::ON_DROID_REPAIR,
                    none.clone(),
                    none,
                    add,
                );
                o.patch.hull_hp = Some(hp - add + r.max(0));
            }
            progress::remember_world_turn(world, id, &o.patch);
            if o.patch.repeats > 0 && world.script_turn_of(star, id).is_some() {
                (self.repeated).extend((0..o.patch.repeats).map(|_| id));
            }
            let became = o
                .patch
                .careers
                .as_mut()
                .map(|k| std::mem::take(&mut k.became));
            // Задержание: прощение врага, отношения, новость и пузырь.
            if let Some(pid) = o.patch.arrest {
                world.npc_arrested(id, pid, o.patch.prison.unwrap_or(0), orders);
            }
            let Some(s) = world.ships.get_mut(&id) else {
                continue;
            };
            let ordered = s.order.kind != OrderKind::None;
            let mut truce = s.ai.truce;
            let dropped = s.ai.dropped.clone();
            let order = apply_outcome_with(&world.rules.balance, s, &o);
            // Сброшенное в «недавно выброшенные» запишет вылет ([`apply_overload`]).
            s.ai.dropped = dropped;
            // Приказ, от которого корабль решал сутки, снят его же ходом: выданный сегодня
            // раньше — согласием на просьбу о помощи — тоже, иначе он вернулся бы из очереди.
            if ordered && s.order.kind == OrderKind::None {
                orders.retain(|x| x.0 != id);
            }
            if progress::decision_recalculates(&o.patch) {
                world.refresh_ship_measures(id);
            }
            if let Some(x) = o.patch.engine_wear {
                world.wear_engine(id, x);
            }
            if let Some(x) = o.patch.artifact_wear {
                world.wear_artifacts(id, x);
            }
            // Ремонт босса — после износа его общей части.
            if o.patch.serviced {
                dominator::service_boss(world, id);
            }
            if let Some(x) = &o.patch.invasion {
                galaxy::apply_invasion(world, x, orders, &mut self.galaxy);
            }
            world.became_outstanding(id, became.unwrap_or_default());
            if let Some(fl) = &o.patch.flag_nodes
                && fl.hull_add > 0
            {
                world.ai.flag_repairs.push((id, fl.hull_add));
            }
            if o.patch.aimed {
                world.ai.aimed.insert(id);
            }
            if let Some(t) = &o.patch.trade {
                let market = match t.station {
                    Some(st) => world.ships.get_mut(&st).and_then(|x| x.market.as_mut()),
                    None => world.planets.get_mut(&t.planet).map(|p| &mut p.econ.market),
                };
                if let Some(market) = market {
                    for (m, d) in market.iter_mut().zip(t.stock) {
                        m.count += d;
                    }
                }
            }
            for &(pid, d) in &o.patch.planet_relations {
                world.player_relation_add(pid, id, d);
            }
            for x in &o.patch.extortions {
                apply_extortion(world, x, Some(truce), orders);
                if x.paid {
                    truce = x.target;
                }
                if log_it {
                    self.extortions.push(x.clone());
                }
            }
            if let Some(b) = &o.patch.bought {
                world.ai.next_item_id = world.ai.next_item_id.max(b.next_item_id);
                world.take_from_shops(&b.taken);
            }
            if let Some(b) = &before {
                world.wear_replay_shed(id, b, &o.patch.wear_log, o.patch.overload.as_ref());
                if let Some(t) = &o.patch.trade {
                    let planet = t.station.is_none().then_some(t.planet);
                    world.npc_deal_events(id, b, planet, &t.log);
                }
            }
            let mut done =
                (o.patch.overload.as_ref()).map_or_else(Vec::new, |x| apply_overload(world, id, x));
            if let Some(b) = &before
                && let Some(now) = world.ships.get(&id).cloned()
            {
                done.extend(o.patch.wear_log.sold_ids());
                world.gone_events(b, &now, &done);
            }
            apply_dominator_patch(world, id, &o.patch);
            if let Some((leader, reason)) = o.patch.partner_leave {
                world.finish_partner_leave(id, leader, reason);
            }
            if !o.patch.home_rel.is_empty() {
                let home = world.ships.get(&id).map_or(0, |s| s.ai.home);
                for &(i, d) in &o.patch.home_rel {
                    if let Some(r) = world
                        .planets
                        .get_mut(&home)
                        .and_then(|p| p.ai.relations.get_mut(i))
                    {
                        *r = (i32::from(*r) + d).clamp(0, 100) as u8;
                    }
                }
            }
            world.add_hails(&o.patch.hails);
            for &(t, _) in &o.patch.slights {
                world.slight(t, id);
            }
            for c in &o.patch.chats {
                world.chat_ether(c);
            }
            if let Some(e) = o.patch.fear_of {
                world.fear_ether(id, e);
            }
            for &(p, c) in &o.patch.reveals {
                world.reveal_series(p, c);
            }
            for &(to, money, yes, recount) in &o.patch.ransom {
                if let Some(r) = recount
                    && let Some(t) = world.ships.get_mut(&to)
                {
                    r.apply(t);
                }
                with_given(world, orders, |w| w.ransom_npc(id, to, money, yes));
            }
            // Цели назначены уже после выкупа, а перемирие в мире их сняло.
            if !o.patch.ransom.is_empty()
                && let (Some(aims), Some(s)) = (&o.patch.aims, world.ships.get_mut(&id))
            {
                crate::targets::set_aims(s, aims);
            }
            if log_it
                && o.patch.bought.is_some()
                && let Some(set) = o.patch.offers.first()
                && let Some(first) = set.offers.first()
            {
                let offers = set
                    .offers
                    .iter()
                    .map(|x| {
                        let kind = match x.weapon {
                            _ if x.kind != shop::OFFER_WEAPON => x.kind,
                            crate::custom_weapons::FIRST.. => crate::custom_weapons::KIND,
                            k => 49 + k,
                        };
                        (kind, x.level, x.size, x.owner)
                    })
                    .collect();
                self.buy_sets.push((id, first.id, offers));
            }
            for set in &o.patch.offers {
                apply_set_rngs(world, set);
                if log_it {
                    self.offer_sets += 1;
                    self.series_log
                        .extend(set.series.iter().map(|&call| SeriesLog {
                            star,
                            planet: set.planet,
                            ship: id,
                            call,
                        }));
                }
            }
            // «Невидимый прогресс»: номера новых предметов и генератор галактики (после наборов предложений).
            if let Some(p) = &o.patch.progress {
                world.ai.next_item_id = world.ai.next_item_id.max(p.next_item_id);
                if let Some(g) = p.galaxy_rng {
                    world.ai.rng = g;
                }
            }
            if o.patch.leave_group {
                leaving.push(id);
            }
            if let Some(ord) = order {
                orders.push((id, ord));
            }
            // Согласившиеся на просьбу этого хода: приказ ложится в очередь выдачи на месте хода просящего — после
            // собственного приказа согласившегося, если он ходил раньше, и до него, если позже.
            for h in &o.patch.helpers {
                world.help_guns(*h);
                if let Some(x) = world.ships.get_mut(&h.ship)
                    && let Some(ord) = help::accept(x, h.target)
                {
                    orders.push((h.ship, ord));
                }
            }
            if let Some(t) = o.patch.pursuit {
                world.follow_targets.insert(id, t);
            }
            // Враг, записанный товарищам по группе на точке ожидания: только поле, приказ каждый выдаст сам.
            for h in &o.patch.alerted {
                if let Some(x) = world.ships.get_mut(&h.ship) {
                    x.ai.enemy = h.target;
                }
            }
            // Завербованные этого хода: напарник, дни контракта, деньги, приказ не «абсолютный».
            for &(x, sum, days) in &o.patch.recruits {
                if let Some(k) = world.ships.get_mut(&x) {
                    // Ведомый уже прошёл свои сутки (стоит в списке дальше лидера) — в день найма вычета нет
                    // (`regress_menu_A` 307: 668 нанят лидером 706, дни 540).
                    let day = world.day;
                    if k.ai.last_day >= i32::try_from(day).unwrap_or(i32::MAX) {
                        world.partner_fresh.retain(|_, d| *d == day);
                        world.partner_fresh.insert(x, day);
                    }
                    ranger::enlist(k, id, sum, days);
                }
            }
            if log_it {
                if self.released {
                    self.log.retain(|d| d.ship != id);
                }
                self.log.push(Decision {
                    ship: id,
                    order,
                    had_order,
                    tag: o.patch.tag,
                });
            }
        }
        for (_, station, plan) in stations {
            world.apply_station_turn(station, plan);
        }
        for (_, id, from, n) in guns {
            world.put_aims(id, from, &n);
        }
        for (_, hero) in hero_days {
            world.refresh_ship_measures(hero);
        }
    }

    /// Конец прохода: сутки заново после перемирия, корабли в гипере, последний обработанный день.
    fn after_turns(
        &mut self,
        world: &mut World,
        (star, scripts): (StarId, bool),
        only: Option<Vec<ShipId>>,
        mut orders: Vec<(ShipId, Order)>,
    ) -> Vec<(ShipId, Order)> {
        // Сутки заново после перемирия: корабли этой
        // звезды из очереди решают ещё раз после всех, их новые приказы заменяют прежние. Приказы звезды в повторе —
        // сегодняшние; ходивший уже после перемирия решает от приказа своего хода, и без нового тот остаётся.
        if only.is_none() {
            loop {
                let again: Vec<ShipId> = world
                    .ai
                    .rerun
                    .iter()
                    .copied()
                    .filter(|k| world.ships.get(k).is_some_and(|s| s.star == star))
                    .collect();
                if again.is_empty() {
                    break;
                }
                world.ai.rerun.retain(|k| !again.contains(k));
                let sub = with_given(world, &mut orders, |w| {
                    self.repeat_days(w, star, &again, scripts)
                });
                orders.retain(|x| !again.contains(&x.0) || sub.iter().all(|n| n.0 != x.0));
                orders.extend(sub);
            }
        }
        if only.is_none() {
            let day = i32::try_from(world.day).unwrap_or(i32::MAX);
            // Общая часть суток — и в гипере; боссы прошли её на своём месте списка ([`Self::hyper_boss_day`]).
            let common: Vec<ShipId> = (world.ships.in_star(star))
                .filter(|s| s.hyper && !s.human && s.player.is_none())
                .filter(|s| s.ai.last_day < day)
                .map(|s| s.id)
                .collect();
            hyper_health(world, &common);
            hyper_common(world, &common);
            #[allow(clippy::type_complexity)]
            let hyper: Vec<(
                ShipId,
                (i32, i32),
                Option<fear::Recount>,
                Option<u32>,
                bool,
            )> = {
                let v = View::new(world);
                world
                    .ships
                    .in_star(star)
                    .filter(|s| s.hyper && !s.human && s.player.is_none())
                    .map(|s| {
                        let r = has_fear(s).then(|| fear::recount(&v, s));
                        let pay = (s.look.label == LABEL_MILITARY && s.ai.sub_kind == 1)
                            .then(|| military::flagship_pay(&v, s))
                            .flatten();
                        (s.id, smooth_speeds(&v, s), r, pay, stay::rearm_due(&v, s))
                    })
                    .collect()
            };
            for (id, (own, enemy), r, pay, armed) in hyper {
                if let Some(s) = world.ships.get_mut(&id) {
                    if armed {
                        (s.gear.equipment.iter_mut())
                            .filter(|i| i.installed)
                            .for_each(stay::rearm);
                    }
                    s.ai.money = pay.unwrap_or(s.ai.money);
                    if let Some(r) = r {
                        r.apply(s);
                    }
                    (s.ai.smooth_speed, s.ai.enemy_speed) = (own, enemy);
                }
            }
            // Дела карьеры рейнджера — и в гипере, после его общей части и страха.
            for id in common {
                if (world.ships.get(&id))
                    .is_some_and(|s| s.look.label == LABEL_RANGER && s.ai.last_day < day)
                {
                    world.career_analysis(id);
                }
            }
            for &id in world.ships.ids_in(star).iter() {
                let s = &world.ships[&id];
                if (s.is_fixed() || s.hyper) && !s.human && s.player.is_none() {
                    world.ships.get_mut(&id).unwrap().ai.last_day = day;
                }
            }
        }
        orders
    }
}

impl Brain for AiBrain {
    fn star_audit(&mut self) -> Option<&mut crate::StarAudit> {
        self.audit.as_mut()
    }

    fn plan_stars(&mut self, world: &World, stars: &[StarId]) {
        self.star_stats = StarStats::default();
        self.pending = opening_batch::prepare(world, stars, &mut self.star_stats);
    }

    fn handles_ship_effects(&self) -> bool {
        true
    }

    fn releases_partners(&self) -> bool {
        true
    }

    fn decide_star(&mut self, world: &mut World, star: StarId) -> Vec<(ShipId, Order)> {
        self.decide_in_order(world, star, false, false)
    }

    fn decide_star_in_day(
        &mut self,
        world: &mut World,
        star: StarId,
    ) -> (Vec<(ShipId, Order)>, bool) {
        let ordered =
            world.ai.decide_only.is_none() && world.ships.in_star(star).any(|s| s.market.is_some());
        let scripts = world.ai.decide_only.is_none() && world.ai.scripts_on;
        (self.decide_in_order(world, star, ordered, scripts), ordered)
    }

    fn runs_scripts(&self) -> bool {
        true
    }

    fn after_decisions(&mut self, world: &mut World, star: StarId) {
        #[cfg(feature = "starstats")]
        let before = world.ai.keller_state;
        keller::after_decisions(world, star);
        #[cfg(feature = "starstats")]
        if world.ai.keller_state != before {
            crate::starstats::record(world, star, |c| c.after += 1);
        }
    }

    fn galaxy_start(&mut self, world: &mut World) {
        if self.day0.is_none() {
            self.day0 = Some(world.day);
        }
        if !self.no_galaxy {
            galaxy::start_of_day(world, &mut self.galaxy);
        }
    }

    fn planet_log(&mut self) -> Option<&mut galaxy::GalaxyLog> {
        (!self.no_galaxy).then_some(&mut self.galaxy)
    }

    fn end_of_star(&mut self, world: &mut World, star: StarId) {
        // Выпавший за день груз долетел.
        world.land_flying(star, |_| true);
        if !self.no_galaxy {
            let day = world.day;
            galaxy::end_of_star(world, star, day, &mut self.galaxy);
        }
    }

    fn decides_takeoffs(&self) -> bool {
        true
    }

    fn assigns_targets(&self) -> bool {
        true
    }

    fn begin_day(&mut self, world: &mut World) {
        self.log.clear();
        self.galaxy.clear();
        self.series_log.clear();
        self.buy_sets.clear();
        self.extortions.clear();
        self.repeated.clear();
        self.offer_sets = 0;
        self.tech = crate::shopdata::tech_level(world);
        self.day0 = Some(world.day);
    }
}
