//! Вид мира для решений звезды: корабли звёзд в порядке списка, расстояния, радиус прыжка, корпус и бак.
//!
//! Мир только читается. Корабли звезды решают с последнего к первому, и каждый следующий видит приказы, врагов и
//! списки подбора уже решивших: их новое состояние лежит в слое поверх мира ([`View::put`]).

use crate::model::*;
use crate::path::Pt;
use crate::speed::{HULL, TANK, round_even};
use std::collections::BTreeMap;

/// Созвездие, которое ИИ обходит стороной.
pub const FORBIDDEN_CONSTELLATION: u32 = 20;

/// Владельцы.
pub const OWNER_DOMINATORS: i32 = 5;
pub const OWNER_PIRATES: i32 = 7;

/// Метки кораблей.
pub const LABEL_DOMINATOR: u8 = 0;
pub const LABEL_RANGER: u8 = 1;
pub const LABEL_TRANSPORT: u8 = 2;
pub const LABEL_PIRATE: u8 = 3;
pub const LABEL_MILITARY: u8 = 4;

/// Стороны контроля звезды: коалиция, доминаторы, пираты.
pub const SIDE_COALITION: u8 = 0;
pub const SIDE_DOMINATORS: u8 = 1;
pub const SIDE_PIRATES: u8 = 2;

/// Предметы оборудования с особыми ролями.
pub const RADAR: u8 = 45;
pub const DROID: u8 = 47;
pub const HOOK: u8 = 48;
pub const DEFENSE: u8 = 49;

/// Коалиционная сторона: расы 0–4.
pub fn coalition(owner: i32) -> bool {
    (0..=4).contains(&owner)
}

/// Вид корабля общей части (`ship_type`): 0 доминатор, 1 рейнджер (и игрок), 2 транспорт, 3 пират, 4 военный,
/// 5 транклюкатор, 6…13 станции.
pub fn kind_of(s: &Ship) -> i32 {
    s.ship_type
}

#[derive(Default)]
struct Roster {
    count: std::sync::OnceLock<usize>,
    ships: std::sync::OnceLock<Vec<ShipId>>,
}

/// Состав загружаем лишь для запрошенных звёзд. Виды без запросов
/// к спискам не обходят всю галактику.
#[derive(Default)]
struct Lists {
    dense: Vec<Roster>,
    sparse: BTreeMap<StarId, Roster>,
    aims: Vec<crate::gov::QuestAims>,
}
impl Lists {
    fn get(&self, star: StarId) -> Option<&Roster> {
        self.dense
            .get(star as usize)
            .or_else(|| self.sparse.get(&star))
    }
}

/// Порядок звёзд сейва для решений и обменной сортировки. Добавленные идут в конце.
pub(crate) fn saved_star_order(w: &World) -> Vec<StarId> {
    let mut remaining = w
        .stars
        .keys()
        .copied()
        .collect::<std::collections::BTreeSet<_>>();
    let mut ids: Vec<_> =
        w.ai.star_order
            .iter()
            .copied()
            .filter(|id| remaining.remove(id))
            .collect();
    ids.extend(remaining);
    ids
}

/// Карта расстояний общая для кораблей. Кэш живёт только в памяти.
#[derive(Debug)]
pub(crate) struct Distances {
    coords: Vec<(StarId, u64, u64)>,
    rows: BTreeMap<StarId, Row>,
}
#[derive(Debug)]
struct Row {
    // Для ИИ и экономики различен порядок при равных расстояниях.
    by_exchange: Vec<StarId>,
    by_id: Vec<StarId>,
    rounded: Vec<i64>,
}

impl Distances {
    fn fits(&self, w: &World) -> bool {
        self.coords.iter().map(|c| &c.0).eq(w.stars.keys())
    }

    fn position(&self, id: StarId) -> Option<(f64, f64)> {
        let i = self.coords.binary_search_by_key(&id, |p| p.0).ok()?;
        let (_, x, y) = self.coords[i];
        Some((f64::from_bits(x), f64::from_bits(y)))
    }

    fn new(w: &World) -> Self {
        let coords = w
            .stars
            .iter()
            .map(|(&id, s)| (id, s.x.to_bits(), s.y.to_bits()))
            .collect::<Vec<_>>();
        // На больших картах оставляем только исходные координаты, без квадратичной таблицы.
        if coords.len() > 512 {
            return Self {
                coords,
                rows: BTreeMap::new(),
            };
        }
        let order = saved_star_order(w);
        let rows = crate::parallel::ordered(&coords, 4, |&(from, _, _)| {
            let mut keys: Vec<_> = order
                .iter()
                .map(|&to| {
                    let d = if from == to {
                        0
                    } else {
                        round_even(w.star_dist(from, to).unwrap()) as i64
                    };
                    (d, to)
                })
                .collect();
            let mut rounded = vec![0; keys.len()];
            for &(d, id) in &keys {
                rounded[coords.binary_search_by_key(&id, |p| p.0).unwrap()] = d;
            }
            exchange_sort(&mut keys);
            let by_exchange = keys.iter().map(|&(_, id)| id).collect();
            keys.sort_unstable();
            let by_id = keys
                .into_iter()
                .map(|(_, id)| id)
                .filter(|&id| id != from)
                .collect();
            (
                from,
                Row {
                    by_exchange,
                    by_id,
                    rounded,
                },
            )
        })
        .into_iter()
        .collect();
        Self { coords, rows }
    }
}

impl World {
    pub(crate) fn prepare_distances(&mut self) {
        // До новой загрузки порядок и ключи сохраняются даже при движении звезды.
        if !self.distances.as_ref().is_some_and(|d| d.fits(self)) {
            self.distances = Some(std::sync::Arc::new(Distances::new(self)));
        }
    }

    pub(crate) fn economic_neighbours(&self, from: StarId) -> Option<&[StarId]> {
        let d = self.distances.as_ref()?;
        d.fits(self).then_some(d.rows.get(&from)?.by_id.as_slice())
    }
}

pub struct View<'w> {
    distances: std::sync::OnceLock<bool>,
    pub w: &'w World,
    lists: std::sync::OnceLock<Lists>,
    /// Корабли гарнизонов — планета и место в её гарнизоне: в списках звёзд их нет, но помнящий врага видит его и там.
    barracks: std::sync::OnceLock<BTreeMap<ShipId, (PlanetId, usize)>>,
    /// Звёзды с коалицией и пиратами по стороне контроля.
    pub coalition_stars: usize,
    pub pirate_stars: usize,
    pub dominator_stars: usize,
    /// Звёзды по возрастанию ID (порядок файла).
    pub star_ids: Vec<StarId>,
    /// Корабли, чьё состояние уже изменили решения этого дня (поверх мира).
    over: BTreeMap<ShipId, Ship>,
    /// Копии кораблей идущего боя (поверх мира): хозяин дрона и прочие — какими стали к этому шагу.
    live: Option<&'w BTreeMap<ShipId, Ship>>,
    /// Сдвиг количества товаров планет от сделок кораблей, решивших раньше (поверх мира).
    stock_over: BTreeMap<PlanetId, [i32; 8]>,
    /// Уже применённые в дереве решений поправки «Бой рядом» у родных планет.
    home_relations: BTreeMap<(PlanetId, usize), u8>,
    /// Состояния генераторов планет и галактики после наборов предложений кораблей, решивших раньше (поверх мира).
    planet_rng_over: BTreeMap<PlanetId, u32>,
    galaxy_rng_over: Option<u32>,
    /// Состояния генераторов звёзд после наборов станций.
    star_rng_over: BTreeMap<StarId, u32>,
    /// Груз, выпавший по вымогательству в ходах раньше, и счётчик
    /// номеров предметов после него.
    flying_over: BTreeMap<StarId, Vec<crate::aidata::AiItem>>,
    item_counter: Option<u32>,
    /// Предметы магазинов, взятые покупками кораблей, решивших раньше (правило «ИИ покупает в магазинах»).
    shop_taken: std::collections::BTreeSet<u32>,
    /// Технологический уровень галактики `Т` на начало суток.
    pub tech: i32,
    /// Наборы предложений кораблям на планетах в этой звезде делаются.
    pub offer_sets: bool,
    /// Боссы считают вторжения в свой ход: полный проход суток звезды.
    pub(crate) invasions: bool,
    pub buy_bind: BTreeMap<(ShipId, u32), u32>,
    /// Корабли игроков, которых решения этого дня уже звали на помощь или обирали (`hail.rs`); выкуп не в счёт.
    pub hailed: Vec<ShipId>,
    /// Корабли, вышедшие из групп освобождения в решениях этого дня: в списках групп мира они ещё есть.
    pub left_group: Vec<ShipId>,
    /// Средняя и наибольшая сила: меняются посреди решений звезды, на месте игрока ([`View::player_measures`]).
    pub avg_strength: f64,
    pub max_strength: f64,
}

/// Обменная сортировка игры: для `i = 0…n−2`, для `j = i…n−1` — обмен `i` и `j`, если ключ `j` строго меньше.
fn exchange_sort<T>(v: &mut [(i64, T)]) {
    for i in 0..v.len().saturating_sub(1) {
        for j in i..v.len() {
            if v[j].0 < v[i].0 {
                v.swap(i, j);
            }
        }
    }
}

impl<'w> View<'w> {
    /// Лёгкий вид для отношений и дальности радара (бой, `combat.rs`): счёт звёзд по сторонам и порядок звёзд, без
    /// списков кораблей звёзд и целей заданий (их отношения не читают).
    pub fn light(w: &'w World) -> View<'w> {
        let (mut coalition_stars, mut pirate_stars, mut dominator_stars) = (0, 0, 0);
        for st in w.stars.values().filter(|st| !st.ai.faction) {
            match st.ai.control[0] {
                SIDE_COALITION => coalition_stars += 1,
                SIDE_PIRATES => pirate_stars += 1,
                SIDE_DOMINATORS => dominator_stars += 1,
                _ => {}
            }
        }
        View {
            w,
            lists: std::sync::OnceLock::from(Lists::default()),
            distances: Default::default(),
            barracks: Default::default(),
            coalition_stars,
            pirate_stars,
            dominator_stars,
            star_ids: w.stars.keys().copied().collect(),
            over: BTreeMap::new(),
            live: None,
            stock_over: BTreeMap::new(),
            home_relations: BTreeMap::new(),
            planet_rng_over: BTreeMap::new(),
            galaxy_rng_over: None,
            star_rng_over: BTreeMap::new(),
            flying_over: BTreeMap::new(),
            item_counter: None,
            shop_taken: std::collections::BTreeSet::new(),
            tech: crate::shopdata::tech_level(w),
            offer_sets: false,
            invasions: false,
            buy_bind: BTreeMap::new(),
            hailed: Vec::new(),
            left_group: Vec::new(),
            avg_strength: w.ai.avg_strength,
            max_strength: w.ai.max_strength,
        }
    }

    pub(super) fn planet_attitude(&self, p: &Planet, i: usize) -> Option<u8> {
        self.home_relations
            .get(&(p.id, i))
            .or_else(|| p.ai.relations.get(i))
            .copied()
    }

    pub(super) fn change_home_attitude(&mut self, home: PlanetId, i: usize, d: i32) -> Option<i32> {
        let old = self.planet_attitude(self.w.planets.get(&home)?, i)?;
        let now = (i32::from(old) + d).clamp(0, 100);
        self.home_relations.insert((home, i), now as u8);
        Some(now)
    }

    /// Показатели корабля с нынешними знаменателями слоя.
    pub(crate) fn measure(&self, s: &Ship) -> crate::aidata::ShipMeasures {
        self.w
            .measure_against(s, self.avg_strength, self.max_strength)
    }

    /// Конец суток игрока `id`, стоящего в списке этой звезды: его показатели, затем средняя и
    /// наибольшая сила — решающие после него видят новые.
    pub(crate) fn player_measures(&mut self, id: ShipId) {
        let Some(mut p) = self.ship(id).cloned() else {
            return;
        };
        p.ai.measures = Some(self.measure(&p));
        self.put(p);
        if let Some((avg, max, ..)) = self.w.strength_by(|id| self.ship(id)) {
            (self.avg_strength, self.max_strength) = (avg, max);
        }
    }

    /// Лёгкий вид посреди боя: корабли из `live` — раньше мира.
    pub(crate) fn in_fight(w: &'w World, live: &'w BTreeMap<ShipId, Ship>) -> View<'w> {
        View {
            live: Some(live),
            ..Self::light(w)
        }
    }

    /// Группа освобождения, в которой корабль состоит сейчас: выход действует сразу.
    pub fn group_of(&self, id: ShipId) -> Option<&'w crate::aidata::Group> {
        if self.left_group.contains(&id) {
            return None;
        }
        self.w.ai.groups.iter().find(|g| g.ships.contains(&id))
    }

    pub fn new(w: &'w World) -> View<'w> {
        Self {
            lists: std::sync::OnceLock::new(),
            ..Self::light(w)
        }
    }

    fn lists(&self) -> &Lists {
        self.lists.get_or_init(|| Self::build_lists(self.w))
    }

    fn build_lists(w: &'w World) -> Lists {
        let mut dense = Vec::new();
        dense.resize_with(w.stars.len() + 1, Roster::default);
        let (players, other) = w.ships.roster_keys(dense.len());
        let sparse = other
            .into_iter()
            .map(|id| (id, Roster::default()))
            .collect();
        let mut aims = Vec::new();
        for id in players {
            let s = &w.ships[&id];
            if !s.ai.aims.is_empty() {
                aims.push((s.player.is_none(), s.player, s.id, s.ai.aims));
            }
        }
        aims.sort_by_key(|a| (a.0, a.1, a.2));
        Lists {
            dense,
            sparse,
            aims: aims.into_iter().map(|a| a.3).collect(),
        }
    }

    /// Для назначения целей нужен список одной звезды, в том же порядке, что в полном виде.
    pub(crate) fn local_ids(w: &World, star: StarId) -> Vec<ShipId> {
        let mut pairs: Vec<_> = w
            .ships
            .in_star(star)
            .filter(|s| !s.hyper)
            .map(|s| (s.list_pos, s.id))
            .collect();
        pairs.sort_unstable();
        pairs.into_iter().map(|(_, id)| id).collect()
    }

    /// Охраняемые игроками корабли (задание вида 4) по порядку слотов.
    pub fn guarded(&self) -> impl Iterator<Item = ShipId> + '_ {
        self.lists()
            .aims
            .iter()
            .map(|a| a.guard)
            .filter(|&g| g != 0)
    }

    /// Корабль охраняет кто-то из игроков (задание вида 4).
    pub fn is_guarded(&self, id: ShipId) -> bool {
        id != 0 && self.lists().aims.iter().any(|a| a.guard == id)
    }

    /// Корабль — цель уничтожения кого-то из игроков.
    pub fn is_kill_target(&self, id: ShipId) -> bool {
        id != 0 && self.lists().aims.iter().any(|a| a.kill == id)
    }

    /// Состояние генератора планеты с учётом наборов кораблей, решивших раньше.
    pub fn planet_rng(&self, p: &Planet) -> u32 {
        self.planet_rng_over.get(&p.id).copied().unwrap_or(p.ai.rng)
    }

    /// Состояние генератора звезды с учётом наборов станций у кораблей, решивших раньше.
    pub fn star_rng(&self, st: &Star) -> u32 {
        self.star_rng_over.get(&st.id).copied().unwrap_or(st.rng)
    }

    /// Состояние генератора галактики с учётом наборов кораблей, решивших раньше.
    pub fn galaxy_rng(&self) -> u32 {
        self.galaxy_rng_over.unwrap_or(self.w.ai.rng)
    }

    /// Следующий номер предмета галактики с учётом выпавшего за день груза.
    pub fn next_item_id(&self) -> u32 {
        self.item_counter.unwrap_or(self.w.ai.next_item_id)
    }

    /// Груз, выпавший в звезде по вымогательству в ходах раньше.
    pub fn flying_extra(&self, star: StarId) -> &[crate::aidata::AiItem] {
        self.flying_over.get(&star).map_or(&[], |v| v.as_slice())
    }

    /// Учесть вымогательство: новое состояние цели, выпавший груз, счётчик номеров предметов.
    pub fn apply_extortion(&mut self, x: &super::extort::Extortion) {
        if let Some(mut t) = self.ship(x.target).cloned() {
            t.ai.rng = x.after.rng;
            t.ai.money = x.after.money;
            t.ai.cargo = x.after.cargo;
            t.gear.cargo = x.after.weight;
            t.ai.enemy = x.after.enemy;
            t.ai.dropped = x.after.dropped.clone();
            // Перемирие: следование цели за вымогателем снято — кто решает позже,
            // решает уже без него; сутки заново — при записи в мир (`World::truce_pair`).
            if x.paid {
                t.ai.pressure = 0.0;
                if crate::ship_talk::follows(&t, x.extorter) {
                    t.order.clear();
                    t.ai.absolute = false;
                }
                crate::targets::drop_aims_at(&mut t, x.extorter);
                self.soften(&mut t, x.extorter);
            }
            self.put(t);
        }
        if let Some(last) = x.items.last() {
            self.set_item_counter(last.id.wrapping_add(1));
            self.flying_over
                .entry(x.star)
                .or_default()
                .extend(x.items.iter().cloned());
        }
    }

    /// Перемирие рейнджера `with` с `t` смягчает враждебное отношение `t` к нему сразу: повтор суток рейнджера уже не видит в плательщике угрозу и врагом его снова не берёт. В мир то же пишет `World::truce_relations`.
    fn soften(&self, t: &mut Ship, with: ShipId) {
        let Some((mut r, i)) = self.ship(with).cloned().zip(self.ranger_index(with)) else {
            return;
        };
        let cfg = &self.w.rules.balance.bargaining;
        // Вражда между ними перемирием уже снята: смотрится само отношение.
        if r.ai.enemy == t.id {
            r.ai.enemy = 0;
        }
        if t.ai.enemy == with {
            t.ai.enemy = 0;
        }
        if r.ship_type != 1
            || t.look.label == LABEL_MILITARY
            || super::relation::relation(self, t, &r) >= cfg.hostility
        {
            return;
        }
        let gain = cfg.truce_gain + self.w.charm_gain(&r, cfg.truce_gain);
        if let Some(x) = t.ai.relations.get_mut(i) {
            *x = (i32::from(*x) + gain).clamp(0, 100) as u8;
        }
    }

    /// Перемирие, которое `t` заключил с рейнджером `r`, поднимает отношение `t` к нему на 30 — это видит уже пересчёт страха сразу после выкупа. В мир то же пишет `World::truce_relations`.
    pub(super) fn grateful(&self, t: &mut Ship, r: &Ship) {
        let Some(i) = self.ranger_index(r.id) else {
            return;
        };
        if r.ship_type != 1 || t.look.label == LABEL_MILITARY {
            return;
        }
        let back = self.w.rules.balance.bargaining.truce_return;
        let gain = back + self.w.charm_gain(r, back);
        if let Some(x) = t.ai.relations.get_mut(i) {
            *x = (i32::from(*x) + gain).clamp(0, 100) as u8;
        }
    }

    /// Учесть сброс при перегрузе (`super::overload`): счётчик номеров и выброшенное — для решающих позже.
    pub fn apply_overload(&mut self, o: &super::overload::Overload) {
        self.set_item_counter(o.next_id);
        self.flying_over
            .entry(o.star)
            .or_default()
            .extend(o.thrown.iter().map(|t| t.0.clone()));
    }

    /// Учесть согласие на просьбу о помощи: враг и следование «абсолютно» у согласившегося.
    /// Завербованный `x` лидером `leader` — виден решающим позже в этой звезде.
    pub fn apply_recruit(&mut self, leader: ShipId, x: ShipId, sum: u32, days: u32) {
        if let Some(mut k) = self.ship(x).cloned() {
            super::ranger::enlist(&mut k, leader, sum, days);
            self.put(k);
        }
    }

    /// Учесть вторжения босса: генератор галактики и отправленные прыжком «абсолютно» — стоящие в
    /// списке раньше босса решают уже с этим приказом.
    pub(crate) fn apply_invasion(&mut self, x: &super::galaxy::Invasion) {
        self.set_galaxy_rng(x.galaxy_rng);
        for f in &x.sent {
            for &id in &f.ships {
                if let Some(mut s) = self.ship(id).cloned() {
                    let (x, y) = self.w.departure_point(&s, f.to).unwrap_or_default();
                    s.order = Order {
                        kind: OrderKind::Jump,
                        obj: f.to,
                        x,
                        y,
                        ..Order::default()
                    };
                    (s.ai.absolute, s.ai.enemy) = (true, 0);
                    self.put(s);
                }
            }
        }
    }

    pub fn apply_help(&mut self, h: &super::help::Helper) {
        if let Some(mut x) = self.ship(h.ship).cloned() {
            super::help::accept(&mut x, h.target);
            if let Some(t) = self.ship(h.target) {
                let aims = self.w.help_aims(&x, t);
                crate::targets::point_guns(&mut x, &aims);
            }
            self.put(x);
        }
    }

    /// Учесть просьбу рейнджера `a` напасть на `t`: отношение `t` к нему `−20` за спрошенного, при итоге < 10 и без врага в звезде враг `t` — просящий.
    pub fn apply_slight(&mut self, t: ShipId, a: ShipId) {
        let Some(i) = self.ranger_index(a) else {
            return;
        };
        let Some(mut x) = self.ship(t).cloned() else {
            return;
        };
        let Some(r) = x.ai.relations.get_mut(i) else {
            return;
        };
        *r = (i32::from(*r) - self.w.rules.balance.assistance.offense).clamp(0, 100) as u8;
        if i32::from(*r) < self.w.rules.balance.conduct.hostile
            && (x.ai.enemy == 0 || self.ship(x.ai.enemy).is_none_or(|e| e.star != x.star))
        {
            x.ai.enemy = a;
        }
        self.put(x);
    }

    /// Учесть вымогательство у игрока, дошедшее до вопроса: вымогатель — враг игрока, если врага в
    /// этой звезде у него не было.
    pub fn apply_demand(&mut self, h: &crate::hail::Hail) {
        if h.is_demand()
            && let Some(mut t) = self.ship(h.to).cloned()
            && super::extort::takes_enemy(self, &t)
        {
            t.ai.enemy = h.from;
            self.put(t);
        }
    }

    /// Учесть задержание `me` на планете `planet`: решающие позже уже без врага и без приказа на
    /// него ([`crate::prison::Arrest`]).
    pub fn apply_arrest(&mut self, me: &Ship, planet: PlanetId) {
        let a = crate::prison::Arrest::of(me, planet);
        let hit: Vec<Ship> = self
            .w
            .ships
            .keys()
            .filter_map(|&id| self.ship(id))
            .filter(|x| a.forgives(x))
            .cloned()
            .collect();
        for mut x in hit {
            let order = x.order;
            if a.forgive(&mut x, &order) {
                x.order.clear();
                x.ai.absolute = false;
            }
            self.put(x);
        }
    }

    /// Части одного решения записываются не обязательно в порядке выдачи номеров.
    pub fn set_item_counter(&mut self, next: u32) {
        self.item_counter = Some(self.next_item_id().max(next));
    }

    /// Учесть предметы, взятые из магазина покупкой (правило «ИИ покупает в магазинах»).
    pub fn take_shop(&mut self, ids: &[u32]) {
        self.shop_taken.extend(ids.iter().copied());
    }

    /// Предмет магазина уже взят покупкой корабля, решившего раньше.
    pub fn shop_taken(&self, id: u32) -> bool {
        self.shop_taken.contains(&id)
    }

    /// Учесть новые состояния генераторов после набора предложений: планеты либо станции и звезды, галактики.
    pub fn set_rngs(&mut self, set: &super::shop::OfferSet) {
        match set.station {
            Some(d) => {
                self.star_rng_over.insert(d.star, d.star_rng);
                self.planet_rng_over.extend(set.ref_planets.iter().copied());
                if let Some(mut x) = self.ship(d.ship).cloned() {
                    x.ai.rng = d.rng;
                    self.put(x);
                }
            }
            None => {
                self.planet_rng_over.insert(set.planet, set.planet_rng);
            }
        }
        self.galaxy_rng_over = Some(set.galaxy_rng);
    }

    /// Учесть тяги генератора галактики вне наборов предложений.
    pub fn set_galaxy_rng(&mut self, r: u32) {
        self.galaxy_rng_over = Some(r);
    }

    /// Положить в слой новое состояние корабля, решившего раньше.
    pub fn put(&mut self, s: Ship) {
        self.over.insert(s.id, s);
    }

    /// Количество товара `k` на планете с учётом сделок кораблей, решивших раньше.
    pub fn stock(&self, p: &Planet, k: usize) -> i32 {
        p.econ.market[k].count + self.stock_over.get(&p.id).map_or(0, |d| d[k])
    }

    /// Учесть сдвиг количества товаров планеты от сделки.
    pub fn add_stock(&mut self, planet: PlanetId, delta: &[i32; 8]) {
        let d = self.stock_over.entry(planet).or_insert([0; 8]);
        for (a, b) in d.iter_mut().zip(delta) {
            *a += b;
        }
    }

    /// Кораблей в списке звезды вместе с идущими в гипер.
    pub fn listed_in(&self, star: StarId) -> usize {
        self.lists().get(star).map_or(0, |g| {
            *g.count.get_or_init(|| self.w.ships.ids_in(star).len())
        })
    }

    pub fn ships_in(&self, star: StarId) -> &[ShipId] {
        let lists = self.lists();
        let Some(group) = lists.get(star) else {
            return &[];
        };
        group.ships.get_or_init(|| Self::local_ids(self.w, star))
    }

    pub fn ship(&self, id: ShipId) -> Option<&Ship> {
        self.over
            .get(&id)
            .or_else(|| self.live.and_then(|l| l.get(&id)))
            .or_else(|| self.w.ships.get(&id))
            .or_else(|| self.in_garrison(id))
    }

    fn in_garrison(&self, id: ShipId) -> Option<&Ship> {
        if id == 0 {
            return None;
        }
        let all = self.barracks.get_or_init(|| {
            let guards = self.w.garrison.iter();
            let placed =
                guards.flat_map(|(p, l)| l.iter().enumerate().map(|(i, s)| (s.id, (*p, i))));
            placed.collect()
        });
        let (planet, i) = all.get(&id)?;
        self.w.garrison.get(planet)?.get(*i)
    }

    /// Есть ли у `leader` ведомые — с уходами и наймом тех, кто в этой звезде решил раньше (и самого решающего).
    pub(crate) fn follower_count(&self, leader: ShipId) -> usize {
        let of = |s: &Ship| s.ai.partner == leader && s.id != leader;
        let known = |id: ShipId| self.w.ships.get(&id).is_some_and(of);
        let kept = (self.w.ships.values().filter(|s| of(s)))
            .filter(|s| self.ship(s.id).is_some_and(of))
            .count();
        kept + (self.over.values().filter(|s| of(s) && !known(s.id))).count()
    }

    /// Приказ — за врагом `enemy`, а тот на планете (или уже в её гарнизоне).
    pub(crate) fn chases_landed(&self, order: &Order, enemy: ShipId) -> bool {
        order.kind == OrderKind::Follow
            && enemy != 0
            && order.obj == enemy
            && self.ship(enemy).is_some_and(|e| e.planet.is_some())
    }

    /// Расстояние между звёздами, округлённое до целого (до чётного при .5).
    fn table(&self) -> Option<&'w Distances> {
        // Проверяем состав звёзд один раз на неизменном виде.
        let d = self.w.distances.as_deref()?;
        self.distances.get_or_init(|| d.fits(self.w)).then_some(d)
    }
    pub fn dist_round(&self, a: StarId, b: StarId) -> i64 {
        if a != b
            && let Some(d) = self.table()
            && let Some(row) = d.rows.get(&a)
            && let Ok(i) = d.coords.binary_search_by_key(&b, |p| p.0)
        {
            return row.rounded[i];
        }
        if let Some(d) = self.table()
            && let (Some((x, y)), Some((u, v))) = (d.position(a), d.position(b))
        {
            return round_even(((x - u).powi(2) + (y - v).powi(2)).sqrt()) as i64;
        }
        self.w
            .star_dist(a, b)
            .map_or(i64::MAX, |d| round_even(d) as i64)
    }

    /// Звезда `z` в радиусе прыжка корабля по точному расстоянию: `Rпр² ≥ Δx² + Δy²`, сумма квадратов — в `f32`.
    pub fn jump_reaches(&self, s: &Ship, z: StarId) -> bool {
        let r = self.jump_radius(s);
        (self.w.star_dist2(s.star, z)).is_some_and(|d2| (r * r) as f64 >= f64::from(d2 as f32))
    }

    /// `топливо div 2 ≥` точного расстояния до звезды `z` (там же).
    pub fn half_tank_reaches(&self, s: &Ship, z: StarId) -> bool {
        let half = self.w.rules.balance.ranger.fuel_div;
        (self.tank(s).zip(self.w.star_dist(s.star, z)))
            .is_some_and(|((fuel, _), d)| f64::from(fuel / half) >= d)
    }

    /// Скорость чужого корабля `x` сейчас: сегодня ещё не ходил — вчерашний последний расчёт; сходил, разогнан или управляется игроком — расчётная.
    pub fn speed_of(&self, x: &Ship) -> f64 {
        let today = i32::try_from(self.w.day).unwrap_or(i32::MAX);
        let waits = !x.human && x.player.is_none() && x.ai.last_day < today && !x.afterburner;
        if waits { x.speed } else { self.w.day_speed(x) }
    }

    /// Все звёзды по возрастанию округлённого расстояния от `from` (индекс 0 — сама звезда) — «список расстояний»
    /// звезды. Игра строит его обменной сортировкой от порядка списка звёзд, со строгим
    /// сравнением ключей: сортировка неустойчивая, и порядок звёзд с равным округлённым расстоянием — итог обменов, а
    /// не номер и не точное расстояние.
    /// Звёзды по расстоянию до ближайшей из `from`; с одной
    /// звездой — как [`View::stars_by_dist`].
    pub fn stars_by_dist_any(&self, from: &[StarId]) -> Vec<StarId> {
        if let [only] = from {
            return self.stars_by_dist(*only);
        }
        let mut v: Vec<(i64, StarId)> = saved_star_order(self.w)
            .into_iter()
            .map(|s| {
                let d = from
                    .iter()
                    .map(|&f| if s == f { 0 } else { self.dist_round(f, s) })
                    .min()
                    .unwrap_or(0);
                (d, s)
            })
            .collect();
        exchange_sort(&mut v);
        v.into_iter().map(|(_, s)| s).collect()
    }

    pub fn stars_by_dist(&self, from: StarId) -> Vec<StarId> {
        if let Some(row) = self.table().and_then(|d| d.rows.get(&from)) {
            return row.by_exchange.clone();
        }
        let mut v: Vec<(i64, StarId)> = saved_star_order(self.w)
            .into_iter()
            .map(|s| {
                (
                    if s == from {
                        0
                    } else {
                        self.dist_round(from, s)
                    },
                    s,
                )
            })
            .collect();
        exchange_sort(&mut v);
        v.into_iter().map(|(_, s)| s).collect()
    }

    /// Планеты звезды в порядке списка.
    pub fn planets_of(&self, star: StarId) -> Vec<&'w Planet> {
        self.w.stars.get(&star).map_or_else(Vec::new, |s| {
            s.planets
                .iter()
                .filter_map(|p| self.w.planets.get(p))
                .collect()
        })
    }

    /// Положение планеты в начале дня.
    pub fn planet_pos(&self, p: &Planet) -> Pt {
        p.pos_at(0.0)
    }

    pub fn hull<'a>(&self, s: &'a Ship) -> Option<&'a GearItem> {
        s.gear.equipment.iter().find(|i| i.kind == HULL)
    }

    /// Вес корпуса и текущие очки; корабль без корпуса в слепке — `None`.
    pub fn hull_points(&self, s: &Ship) -> Option<(i32, i32)> {
        self.hull(s).map(|h| (h.size, h.hp))
    }

    /// Корпус цел.
    pub fn hull_full(&self, s: &Ship) -> bool {
        self.hull_points(s).is_none_or(|(w, hp)| hp >= w)
    }

    /// Сломано что-то из надетого.
    pub fn gear_broken(&self, s: &Ship) -> bool {
        s.gear
            .equipment
            .iter()
            .any(|i| i.installed && i.broken && i.kind != HULL)
    }

    /// Корабль повреждён: корпус не цел или сломано надетое.
    pub fn damaged(&self, s: &Ship) -> bool {
        !self.hull_full(s) || self.gear_broken(s)
    }

    /// Топливо и ёмкость установленного бака.
    pub fn tank(&self, s: &Ship) -> Option<(u32, u8)> {
        s.gear
            .equipment
            .iter()
            .find(|i| i.kind == TANK && i.installed)
            .map(|t| (t.fuel, t.cap))
    }

    pub fn tank_full(&self, s: &Ship) -> bool {
        self.tank(s).is_some_and(|(f, c)| f >= u32::from(c))
    }

    /// Радиус прыжка: `min(топливо + собственный бонус 1, дальность прыжка двигателя с бонусами)`; без бака или двигателя — 0.
    pub fn jump_radius(&self, s: &Ship) -> i64 {
        let Some((fuel, _)) = self.tank(s) else {
            return 0;
        };
        let own: i64 = s
            .gear
            .bonuses
            .iter()
            .find(|b| b.0 == 1)
            .map_or(0, |b| i64::from(b.1));
        let Some(range) = self.w.engine_jump_range(s) else {
            return 0;
        };
        (i64::from(fuel) + own).min(range)
    }

    /// Есть годное орудие для выбора врага: надето, исправно и годно по технологии; боезапас ракетного не смотрится.
    pub fn armed(&self, s: &Ship) -> bool {
        s.gear
            .equipment
            .iter()
            .any(|i| super::power::weapon_usable(self.w, s, i))
    }

    /// Есть чем стрелять: годное орудие, а у ракетного (виды выстрела 5…7) ещё и боезапас > 0 — страх, отступление
    /// пирата, отход военного к флагману, манёвр флагмана.
    pub fn armed_ready(&self, s: &Ship) -> bool {
        s.gear
            .equipment
            .iter()
            .any(|i| crate::targets::battle_ready(self.w, s, i))
    }

    /// Годный грузовой крюк: надет, исправен и годен по технологии.
    pub fn hook<'a>(&self, s: &'a Ship) -> Option<&'a GearItem> {
        s.gear
            .equipment
            .iter()
            .find(|i| i.kind == HOOK && i.installed && !i.broken && self.w.usable_by_tech(s, i))
    }

    /// Грузовой крюк надет, исправность и технология не смотрятся — выбор врага пиратом и рейнджером, вымогательство.
    pub fn hook_on(&self, s: &Ship) -> bool {
        s.gear
            .equipment
            .iter()
            .any(|i| i.kind == HOOK && i.installed)
    }

    /// Дальность грузового крюка: предмет и бонус вида 21 (`bonHookRadius`).
    pub fn hook_range(&self, s: &Ship) -> Option<i32> {
        self.hook(s)
            .map(|i| self.w.hook_radius(s, i).round_ties_even() as i32)
    }

    /// Радиус связи: дальность радара с бонусами, артефактами и стимулятором ([`World::radar_dist`]), но не меньше 500.
    pub fn radar_range(&self, s: &Ship) -> f64 {
        (self.w.radar_dist(s)).max(self.w.rules.balance.conduct.radar)
    }

    /// Ремонтный дроид надет и исправен.
    pub fn has_droid(&self, s: &Ship) -> bool {
        s.gear
            .equipment
            .iter()
            .any(|i| i.kind == DROID && i.installed && !i.broken)
    }

    /// Надетый бак сломан.
    pub fn tank_broken(&self, s: &Ship) -> bool {
        s.gear
            .equipment
            .iter()
            .any(|i| i.kind == TANK && i.installed && i.broken)
    }

    /// Корабль вне планеты, станции и гипера (виден в космосе звезды).
    pub fn in_space(&self, s: &Ship) -> bool {
        !s.hyper && s.planet.is_none() && s.docked.is_none()
    }

    /// Коалиция не разгромлена: день её поражения — 0. Без единой звезды она
    /// жива, пока поражение не записано.
    pub fn coalition_lives(&self) -> bool {
        self.w.ai.boss_turns.get(13).is_none_or(|d| *d == 0)
    }

    /// Звезда под доминаторами: сторона контроля — доминаторы.
    pub fn dominated(&self, star: StarId) -> bool {
        self.w
            .stars
            .get(&star)
            .is_some_and(|s| s.ai.control[0] == SIDE_DOMINATORS)
    }

    /// Сколько доминаторов в звезде (в космосе).
    pub fn count_dominators(&self, star: StarId) -> usize {
        self.ships_in(star)
            .iter()
            .filter(|id| self.w.ships[id].look.label == LABEL_DOMINATOR)
            .count()
    }

    /// Номер дня для формул «патрульный день» и прочих.
    pub fn day(&self) -> u32 {
        self.w.day
    }

    /// Место рейнджера в списке рейнджеров галактики (индекс в списках отношений).
    pub fn ranger_index(&self, id: ShipId) -> Option<usize> {
        self.w.ai.ranger_ids.iter().position(|r| *r == id)
    }
}
