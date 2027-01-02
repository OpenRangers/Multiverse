//! Расчёт дня.
//!
//! День считается по звёздам в порядке ID. Для каждой звезды: скорости кораблей по снаряжению, взлёты NPC заново с
//! текущим номером дня, план каждого корабля, применение
//! планов (положение, посадка, прыжок, приход), плёнка из узлов пути. Затем перешедшие в гипер переносятся в списки
//! звёзд назначения, планеты сдвигаются по орбитам, номер дня растёт.
//!
//! Решения о новых приказах — не здесь: их принимает [`Brain`] ([`crate::AiBrain`]); без него свободный корабль
//! стоит.

use crate::model::*;
use crate::path::Node;
use crate::plan::{Ctx, End, Plan};
use mv_film::{
    AsteroidTrack, Event, EventKind, FRAMES, Film, Key, PlanetTrack, PointKey, ShipTrack,
};
use std::collections::BTreeMap;

/// Шагов дня в звезде, где есть корабль игрока, и в остальных.
pub const STEPS_PLAYER_STAR: usize = 200;
pub const STEPS_OTHER_STAR: usize = 50;

/// Прирост внутренней альфы за шаг пути при взлёте и выходе из чёрной дыры.
const TAKEOFF_ALPHA_STEP: f64 = 1.338_75;
const HOLE_EXIT_ALPHA_STEP: f64 = 1.275;

#[derive(Clone, Debug, Default)]
pub struct DayResult {
    /// День, который посчитан.
    pub day: u32,
    /// Плёнки звёзд.
    pub films: BTreeMap<StarId, Film>,
    /// Предметы звёзд игроков, выброшенные и пропавшие за этот же день: вид и запись для плёнки.
    pub fallen: Vec<(StarId, crate::look::SpaceItem, GearItem)>,
    connections: BTreeMap<(StarId, ShipId), u16>,
}

impl DayResult {
    /// Коэффициенты для существующего поля script_visibility. Альфа считается
    /// от кадра плёнки, а не от первого кадра корабля.
    pub fn connected_visibility(&self, star: StarId, ship: ShipId) -> Option<(f32, f32)> {
        let from = *self.connections.get(&(star, ship))?;
        let left = (FRAMES - 1).saturating_sub(from);
        if left <= 1 {
            Some((1., 0.))
        } else {
            let step = 1. / f32::from(left);
            Some((-f32::from(from) * step, step))
        }
    }
}

pub trait Brain {
    /// Обновляет ли мозг эффекты сам в общей части суток корабля?
    fn handles_ship_effects(&self) -> bool {
        false
    }

    /// Уходит ли ведомый от лидера в свой ход? Иначе его уход решает конец суток напарников.
    fn releases_partners(&self) -> bool {
        false
    }

    /// Начало расчёта дня (до всего).
    fn begin_day(&mut self, _world: &mut World) {}

    fn star_audit(&mut self) -> Option<&mut crate::StarAudit> {
        None
    }

    /// Подготовить локальную часть решений по единому срезу после начала суток галактики.
    fn plan_stars(&mut self, _world: &World, _stars: &[StarId]) {}

    /// Решает ли «мозг» сам, перевыдавать ли ожидающий взлёт NPC. Без «мозга»
    /// ожидающие взлёты NPC пересчитываются всегда.
    fn decides_takeoffs(&self) -> bool {
        false
    }

    /// Назначают ли NPC цели своим орудиям после решений; без «мозга» цели остаются как в слепке.
    fn assigns_targets(&self) -> bool {
        false
    }

    /// Решения кораблей звезды `star` по состоянию мира сейчас (номер дня — `world.day`): приказы для выдачи.
    fn decide_star(&mut self, _world: &mut World, _star: StarId) -> Vec<(ShipId, Order)> {
        Vec::new()
    }

    /// Полный ход звезды. Второй результат сообщает, учтены ли станции между
    /// решениями кораблей. Для отдельного приказа скрипта остаётся `decide_star`.
    fn decide_star_in_day(
        &mut self,
        world: &mut World,
        star: StarId,
    ) -> (Vec<(ShipId, Order)>, bool) {
        (self.decide_star(world, star), false)
    }

    /// Суточные дела галактики: после звёзд игроков, до остальных звёзд.
    fn galaxy_start(&mut self, _world: &mut World) {}

    /// Конец суток звезды `star`: дела гарнизонов. Для остальных звёзд — после движения кораблей
    /// этой звезды; для звёзд игроков — в подготовке следующего дня, перед решениями кораблей.
    fn end_of_star(&mut self, _world: &mut World, _star: StarId) {}

    /// Налёты — ход самой планеты. Без галактического ИИ их не разыгрываем.
    fn planet_log(&mut self) -> Option<&mut crate::ai::galaxy::GalaxyLog> {
        None
    }

    /// Ведёт ли «мозг» сутки скриптов вместе с сутками кораблей; иначе они идут отдельным проходом
    /// после решений звезды ([`World::scripts_star`]).
    fn runs_scripts(&self) -> bool {
        false
    }

    fn after_decisions(&mut self, _world: &mut World, _star: StarId) {}

    /// Конец расчёта: номер дня уже увеличен, подготовка звёзд игроков сделана.
    fn end_of_day(&mut self, _world: &mut World) {}
}

/// Без ИИ: свободные корабли стоят, пока приказ не придёт откуда-то ещё.
pub struct NoBrain;

impl Brain for NoBrain {}

/// Кадр плёнки, на котором корабль занимает узел с номером `n` (с 1): `round(n · 200 / число шагов)`.
/// Шаг, на котором уходящий телепортом растаял: прозрачность 510 − 3,825 за шаг.
const TELEPORT_FADE_STEPS: usize = 134;

pub(crate) fn frame_of(n: usize, steps: usize) -> u16 {
    ((n as f64) * f64::from(FRAMES - 1) / steps as f64).round() as u16
}

/// Ворота ухода в гипер: от последнего узла прямого начала пути (курс ещё как в начале
/// суток; если поворот с первого узла — от начала) на 180 вперёд по курсу.
impl World {
    /// Подпись звезды `other` под воротами корабля `id` в звезде `star`: корабль не доминатор,
    /// его дальность прыжка не меньше `round(расстояние между звёздами)`, а `other` не в созвездии 20 или оно открыто.
    /// Похищение и перелёт по очереди подпись снимают — это у места события.
    fn gate_named(&self, id: ShipId, star: StarId, other: StarId) -> bool {
        let Some(s) = self.ships.get(&id) else {
            return false;
        };
        if s.owner == crate::ai::view::OWNER_DOMINATORS
            || s.look.label == crate::ai::view::LABEL_DOMINATOR
        {
            return false;
        }
        let reach = self
            .star_dist(star, other)
            .is_some_and(|d| self.jump_range(s) >= d.round_ties_even());
        let open = self
            .ai
            .constellations
            .iter()
            .find(|c| c.stars.contains(&other))
            .is_none_or(|c| c.id != 20 || c.visible);
        reach && open
    }
}

fn gate_out(plan: &Plan) -> (f32, f32) {
    let fin = plan.nodes.last().map_or(plan.start.h, |n| n.h);
    let same = |h: f64| crate::path::delta(h, fin).abs() <= 1e-3;
    let mut at = plan.start;
    for n in plan.nodes.iter().rev() {
        if !same(n.h) {
            break;
        }
        at = *n;
    }
    let o = crate::path::polar(at.h, 180.0);
    ((at.x + o.0) as f32, (at.y + o.1) as f32)
}

/// Ворота прихода из гипера: на пути прихода 150 не доходя до его конца (от конца назад к началу);
/// путь короче — его начало.
fn gate_in(plan: &Plan) -> (f32, f32) {
    let pts: Vec<(f64, f64)> = std::iter::once(plan.start.pt())
        .chain(plan.nodes.iter().map(Node::pt))
        .collect();
    let mut left = 150.0;
    for w in pts.windows(2).rev() {
        let (a, b) = (w[0], w[1]);
        let d = crate::path::dist(a, b);
        if d >= left {
            let t = left / d;
            return (
                (b.0 + (a.0 - b.0) * t) as f32,
                (b.1 + (a.1 - b.1) * t) as f32,
            );
        }
        left -= d;
    }
    (pts[0].0 as f32, pts[0].1 as f32)
}

fn key_of(frame: u16, n: &Node) -> Key {
    Key {
        frame,
        x: n.x as f32,
        y: n.y as f32,
        angle: n.h as f32,
    }
}

/// Ключи плёнки по узлам пути: начало в кадре 0, узлы `n` на кадрах `frame_of(n)`. Узлы, лежащие на прямой с
/// равномерным ходом и равномерным поворотом, не нужны — клиент восстановит их линейной интерполяцией. `idle` — шаги
/// простоя на втягивании крюком (по возрастанию): узел ставится на шаг, на котором корабль до него дошёл, а на шагах
/// простоя корабль стоит.
fn track_keys(start: Node, nodes: &[Node], steps: usize, idle: &[usize]) -> Vec<Key> {
    let mut all: Vec<Key> = vec![key_of(0, &start)];
    let mut step = 0;
    let mut k = 0;
    let mut prev = start;
    for n in nodes {
        // Шаги простоя перед этим узлом: корабль стоит на прежнем узле.
        while k < idle.len() && idle[k] == step {
            step += 1;
            k += 1;
            let f = frame_of(step, steps);
            if all.last().is_some_and(|x| x.frame == f) {
                all.pop();
            }
            all.push(key_of(f, &prev));
        }
        step += 1;
        let f = frame_of(step, steps);
        if all.last().is_some_and(|x| x.frame == f) {
            all.pop();
        }
        all.push(key_of(f, n));
        prev = *n;
    }
    let mut out: Vec<Key> = Vec::with_capacity(all.len());
    for i in 0..all.len() {
        if i > 0 && i + 1 < all.len() {
            let (a, b, c) = (out[out.len() - 1], all[i], all[i + 1]);
            let (ta, tb) = (f32::from(b.frame - a.frame), f32::from(c.frame - b.frame));
            let slope = |p: f32, q: f32, dt: f32| (q - p) / dt;
            let straight = (slope(a.x, b.x, ta) - slope(b.x, c.x, tb)).abs() < 1e-3
                && (slope(a.y, b.y, ta) - slope(b.y, c.y, tb)).abs() < 1e-3;
            let turn_a = ((b.angle - a.angle + 540.0).rem_euclid(360.0) - 180.0) / ta;
            let turn_b = ((c.angle - b.angle + 540.0).rem_euclid(360.0) - 180.0) / tb;
            if straight && (turn_a - turn_b).abs() < 1e-3 {
                continue;
            }
        }
        out.push(all[i]);
    }
    out
}

impl World {
    /// Посчитать день: мир переходит к следующему дню, возвращаются плёнки звёзд.
    /// Выброшенное ([`World::let_fly`]) долетело: запись «летящих» звезды снимается; не вставшее в звезду на шагах ложится
    /// в точку цели.
    fn land_script_items(&mut self, star: StarId) {
        let Some(items) = self.ai.script_landing.remove(&star) else {
            return;
        };
        if let Some(st) = self.stars.get_mut(&star) {
            for mut it in items {
                if let Some(k) = st.ai.flying.iter().position(|f| f.id == it.id) {
                    let f = st.ai.flying.remove(k);
                    (it.x, it.y) = (f.x, f.y);
                    // Уже вставший в звезду остаётся, где есть: появившийся на последнем шаге — в точке сброса.
                    if !st.items.iter().any(|i| i.id == it.id) {
                        st.ai.items.push(f);
                        st.items.push(it);
                    }
                }
            }
        }
    }

    /// Один пересчёт «дней без игрока» и уровня присутствия звезды: звезда
    /// игрока (корабль любого игрока партии в ней, в том числе идущий к ней в гипере) — дни 0, уровень +1 до 90; прочая —
    /// дни +1, уровень −1 до 0. Идёт в начале суток звезды и ещё раз в её подготовке.
    fn presence_step(&mut self, star: StarId, player: bool) {
        let top = self.rules.balance.voyage.presence;
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        if player {
            st.days_without_player = 0;
            st.presence = (st.presence + 1).min(top);
        } else {
            st.days_without_player = st.days_without_player.saturating_add(1);
            st.presence = (st.presence - 1).max(0);
        }
    }

    /// Проверка стыковок: по списку звезды с первого, снятый приказ сразу виден
    /// следующим. Садится на корабль или станцию с приказом — приказ теряет цель, а при её телепорте (и внутри своей
    /// звезды) — садящийся; взлетает от носителя с приказом, не телепортом, — приказ теряет носитель. Закреплённый
    /// скриптом приказ не снимается.
    pub(crate) fn docking_check(&mut self, star: StarId) {
        let mut ids: Vec<(u32, ShipId)> = (self.ships.in_star(star))
            .filter(|s| match s.order.kind {
                OrderKind::Land => s.order.obj & OBJ_SHIP_BIT != 0,
                OrderKind::TakeOff => s.docked.is_some(),
                _ => false,
            })
            .map(|s| (s.list_pos, s.id))
            .collect();
        ids.sort_unstable();
        for (_, id) in ids {
            let Some(s) = self.ships.get(&id) else {
                continue;
            };
            let landing = s.order.kind == OrderKind::Land;
            let at = match s.order.kind {
                OrderKind::Land => s.order.obj & !OBJ_SHIP_BIT,
                OrderKind::TakeOff => s.docked.unwrap_or(0),
                // Приказ снят раньше в этом обходе.
                _ => continue,
            };
            let loser = match self.ships.get(&at).map(|t| t.order.kind) {
                None | Some(OrderKind::None) => continue,
                Some(OrderKind::Teleport) if landing => id,
                Some(OrderKind::Teleport) => continue,
                Some(_) => at,
            };
            if let Some(s) = self.ships.get_mut(&loser)
                && s.ai.script_absolute == 0
            {
                s.order.clear();
                s.ai.absolute = false;
            }
        }
    }

    pub fn next_day(&mut self) -> DayResult {
        self.next_day_with(&mut NoBrain)
    }

    /// То же с ИИ, который выдаёт приказы перед расчётом.
    ///
    /// Порядок суток: звёзды игроков (решения их кораблей приняты в подготовке дня и лежат в
    /// мире — здесь исполняются как есть), перенос ушедших в гипер, дела галактики, остальные звёзды по порядку
    /// (решения кораблей, движение, дела планет и их экономика), перенос ушедших в гипер, следующий день и подготовка
    /// звёзд игроков (дела планет и экономика, потом решения кораблей с номером следующего дня). У одного игрока
    /// подготовка бывает, только когда он ждёт хода в обычном космосе; без неё его звезда идёт как прочие.
    pub fn next_day_with(&mut self, brain: &mut dyn Brain) -> DayResult {
        self.next_day_observed(brain, &mut |_| {})
    }

    /// То же с уведомлением о начале этапа. Часы и сбор статистики остаются
    /// у вызывающего кода, обработчик не получает доступа к миру.
    pub fn next_day_observed(
        &mut self,
        brain: &mut dyn Brain,
        stage: &mut dyn FnMut(&'static str),
    ) -> DayResult {
        // Разговора Келлера ждёт бой аркады, а сутки идут у остальных: окно его
        // игрока остаётся, но игрок скриптов на эти сутки — обычный.
        let keller = self.players.values().find(|p| self.keller_talking(p.id));
        let keller = keller.map(|p| p.ship);
        if keller.is_some() {
            self.script_speaker = None;
        }
        let pages = self.pages_seen();
        let r = self.day_observed(brain, stage, keller);
        self.pages_aged(pages);
        if (self.players.values()).any(|p| p.ship_talk.is_some() && keller == Some(p.ship)) {
            self.script_speaker = keller;
        }
        r
    }

    fn day_observed(
        &mut self,
        brain: &mut dyn Brain,
        stage: &mut dyn FnMut(&'static str),
        keller: Option<ShipId>,
    ) -> DayResult {
        let day = self.day;
        // Окно о купленном корпусе так и не закрыто (игрок ушёл из сети, таймер хода) — событие 43 до суток.
        for p in self.players.keys().copied().collect::<Vec<_>>() {
            self.hull_window_closed(p);
            self.recheck_takeoff(p);
        }
        self.clan_story();
        self.wb_departures();
        // Чей экран места открыт к концу хода — до суток: они могут увести корабль или посадить другой.
        let opened = self.open_places();
        self.finish_terron_transition();
        self.prepare_distances();
        self.day_sounds.clear();
        // Конец хода гасит режим своей цели на карте.
        for p in self.players.values_mut() {
            p.custom_target = None;
        }
        self.place_screens_day();
        self.script_film_flags.clear();
        // Плёнка суток пишется с их начала: дыры, созданные кодом до движения, — уже в ней ([`Self::hole_made`]).
        let holes_before = self.hole_marks();
        self.holes_film.clear();
        self.film_stars = self.player_stars();
        self.fought.clear();
        // «Конец хода» и взлёт чистят сообщения до всего расчёта.
        self.turn_end_messages();
        let after_terron = std::mem::take(&mut self.after_terron);
        let still = self.cheat_stasis();
        // Взлёт игрока — глобальный запуск со входом 1, перед сутками его звезды, по номерам
        // игроков.
        let leaving: Vec<(ShipId, StarId)> = self
            .players
            .values()
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|s| {
                (s.order.kind == OrderKind::TakeOff || self.locked_takeoff(s.id))
                    && (s.planet.is_some() || s.docked.is_some())
            })
            // После боя с Терроном — ни ходовых кодов, ни запуска.
            .filter(|s| !after_terron.contains(&s.id))
            .map(|s| (s.id, s.star))
            .collect();
        for (sid, star) in leaving {
            // Коды дня скриптов — сразу после принятого приказа «взлёт», до запуска.
            self.player_scripts_turn(sid);
            self.locked_goods_back(sid);
            self.player_launch(sid, star, 1, None);
        }
        let reissue = !brain.decides_takeoffs();
        // Ответы на оклики ИИ прошлого дня — команды суток до расчёта.
        // Сутки игроков до решений: ожидающая цель — приказ «следовать».
        // Разговор с кораблём, не закрытый к расчёту дня, — «выход» (`ship_talk.rs`), ждавшие за ним — не открываются;
        // разговор Келлера `keller` ведёт бой аркады.
        self.script_dialogs.clear();
        self.talk_views.clear();
        self.script_flow.in_day = true;
        self.ship_talks_close_all(keller);
        // Ответы на оклики — до суток игроков: «да» на помощь даёт ожидающую цель, и приказ «следовать» выходит в эти
        // же сутки.
        self.resolve_hails();
        self.player_follow_day();
        // Многодневный перелёт: кто готов к суткам и что сломано (`flight.rs`) — после ответов на оклики: якорь камеры
        // плёнки — по приказу «следовать» за целью, «двигать обязательно».
        let mut flight = self.flight_start();
        if !self.storage.is_empty() || !self.stored_items.is_empty() {
            // Страницы строятся сразу всем, кто делит склад: второй раз за сутки они вышли бы теми же.
            let mut done = std::collections::BTreeSet::new();
            for sid in self.players.values().map(|p| p.ship).collect::<Vec<_>>() {
                if !done.contains(&sid) && self.storage_at_landing(sid) {
                    done.extend(self.store_mates(sid));
                }
            }
        }
        // Стазис: номер суток стоит, но сутки самого игрока идут каждый ход.
        if still {
            let before = i32::try_from(self.day).unwrap_or(i32::MAX) - 1;
            for id in self.players.values().map(|p| p.ship).collect::<Vec<_>>() {
                self.ai.health_done.remove(&id);
                if let Some(s) = self.ships.get_mut(&id) {
                    s.ai.last_day = s.ai.last_day.min(before);
                }
            }
        }
        // Отсюда до подготовки — сутки звёзд и галактики: артефактам трюма нужны два артефактора.
        self.two_artefactors = true;
        // «Конец хода»: сутки игрока, ещё не прошедшие в подготовке, — первыми, до решений
        // остальных кораблей звезды; севший и взлетающий пройдут их на своём месте списка.
        let first: Vec<ShipId> = (self.players.values())
            .filter_map(|p| self.ships.get(&p.ship))
            .filter(|s| still || self.prepared.contains(&s.star) || crate::targets::in_space(s))
            .map(|s| s.id)
            .collect();
        for sid in first {
            // Прочие корабли звезды прибавку «дней без игрока» получат после: у всех будет 1.
            if self.player_day(sid) {
                self.seen_by_player(sid, false);
            }
        }
        stage("players");
        brain.begin_day(self);
        let star_ids: Vec<StarId> = self.stars.keys().copied().collect();
        // Первые сутки предпрогона — только сутки галактики: звезда игрока в них не идёт.
        let resting = if self.ai.prerun && day == 0 {
            self.player_stars()
        } else {
            Vec::new()
        };
        let pstars: Vec<StarId> = (self.player_stars().into_iter())
            .filter(|s| !resting.contains(s))
            .collect();
        let bare: Vec<StarId> = (star_ids.iter().copied())
            .filter(|s| self.bare_day(*s))
            .collect();
        // Звезда сюжетного игрока: её дыры снимаются посреди её суток, если они идут
        // с плёнкой; без неё — общими делами галактики.
        self.hole_mid_star = crate::scripts::script_player(self)
            .and_then(|id| self.ships.get(&id))
            .map(|s| s.star)
            .filter(|s| pstars.contains(s) && !still && self.star_films(*s));
        self.holes_mid.clear();
        self.film_stars.clone_from(&pstars);
        // «Дни без игрока» и уровень присутствия звёзд игроков; прочие звёзды — в начале своих суток, ниже.
        for &sid in &pstars {
            self.presence_step(sid, true);
        }
        // «Дни без игрока» у кораблей: +1 в общей части суток корабля, до его дел; у кораблей звезды
        // игрока, чьи сутки уже прошли при подготовке в конце прошлых суток, — тогда же ([`Self::bump_unseen`]). Корабль в
        // гипере в начале суток теряет «победы в текущей системе».
        let today = i32::try_from(self.day).unwrap_or(i32::MAX);
        let questing = self.questing_ships();
        let party = self.own_day_ships();
        for s in self.ships.values_mut() {
            let own = s.human || s.player.is_some();
            // Стазис: номер суток стоит, у кораблей мира сутки не идут.
            if still && !own {
                continue;
            }
            // У игроков партии — в их сутках ([`Self::player_day`]).
            if !party.contains(&s.id) && !bare.contains(&s.star) && (still || s.ai.last_day < today)
            {
                s.ai.no_player_days = s.ai.no_player_days.saturating_add(1);
                if own {
                    s.stay_day(questing.contains(&s.id));
                }
            }
            if s.hyper {
                s.ai.system_wins = [0; 4];
            }
        }
        let mut films = BTreeMap::new();
        let mut jumped: Vec<(ShipId, StarId)> = Vec::new();
        let econ_after = std::mem::take(&mut self.econ_after);
        // Звёзды игроков, чьи планеты прошли орбиту этих суток вместе со звездой.
        let mut turned: Vec<StarId> = Vec::new();
        // Звёзды, чьи сутки пишут плёнку.
        let mut filmed: Vec<StarId> = Vec::new();
        for &sid in star_ids.iter().filter(|s| pstars.contains(s)) {
            #[cfg(feature = "rngtrace")]
            crate::ai::rng::trace::ctx(10_000 + sid);
            let short = bare.contains(&sid);
            let unprepared = !still && !short && !self.prepared.contains(&sid);
            let as_normal = !still && (unprepared || econ_after.contains(&sid));
            // Пишется ли плёнка, решается один раз, до самих суток.
            self.filming = Some((sid, self.star_films(sid)));
            if self.filming == Some((sid, true)) {
                filmed.push(sid);
            }
            // Стазис: из суток звезды до шагов — только сутки её игроков (они уже прошли, выше).
            if still {
                self.flagships_energy(sid);
            }
            if unprepared {
                // Новость звезды — первой в её сутках, до решений и боя.
                self.star_news(sid);
                // Вылет астероидов — в начале суток звезды, до решений.
                self.prepare_rocks(sid, None);
                // Положение кораблей — до решений, с конца списка.
                self.star_standings(sid);
                self.decide(brain, sid);
            }
            // Код состояний кораблей скриптов ИИ ведёт в сутках самих кораблей, вместе с решениями;
            // без него — здесь, а у подготовленной звезды — в подготовке ([`World::prepare_star`]).
            if as_normal {
                if !brain.runs_scripts() {
                    self.scripts_star(sid);
                }
                self.scripts_before_health(|star| star == sid);
            }
            if !still && !short {
                self.free_flights(brain, sid);
            }
            self.script_film_flags.entry(sid).or_default()[0] = self.ships.in_star(sid).any(|s| {
                s.gear.equipment.iter().any(|it| {
                    it.installed
                        && (50..=68).contains(&it.kind)
                        && it.target.0 != 0
                        && (self.is_player_ship(s)
                            || (it.target.0 == crate::targets::TARGET_SHIP
                                && self
                                    .ships
                                    .get(&it.target.1)
                                    .is_some_and(|t| self.is_player_ship(t))))
                })
            });
            self.film_step = Some((sid, 0));
            self.act_step(sid, 0, &[]);
            self.film_step = None;
            self.mark_fought(sid, false);
            let spins = if still {
                self.stop_planets(sid)
            } else {
                Vec::new()
            };
            let sound = self.sound_gear(sid);
            let (film, j) = self.run_star(brain, sid, reissue, &[], stage, Vec::new());
            flight.note_broken(self, &sound);
            for (pid, speed) in spins {
                if let Some(p) = self.planets.get_mut(&pid) {
                    p.orbit_speed = speed;
                }
            }
            stage("players");
            films.insert(sid, film);
            jumped.extend(j);
            // Как у обычной звезды: дела планет после шагов видят их уже на новом месте.
            if as_normal || short {
                self.turn_orbits(sid);
                turned.push(sid);
            }
            // Конец суток звезды: положение кораблей и бой, Террон дошёл до звезды.
            self.star_battle(sid);
            if !still {
                self.terron_arrival(sid);
            }
            // Ожидающая цель игрока ушла — снять.
            self.player_follow_end(sid);
            if short {
                self.land_flying(sid, |_| true);
            }
            if as_normal {
                brain.end_of_star(self, sid);
                self.economy_star_with(sid, brain.planet_log());
            }
            // Ещё раз положение и награды за освобождение — у любой звезды в конце её суток, даже когда сутки планет
            // прошли в подготовке.
            self.star_standings(sid);
            self.liberation_rewards(sid);
            self.filming = None;
        }
        self.film_stars.clear();
        // Игрок ушёл в прыжок в своей звезде: при переносе в гипер галактика выбирает эффект прыжка — тяги делает начало суток галактики.
        let fresh: Vec<ShipId> = jumped
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| self.ships.get(id).is_some_and(|s| self.is_player_ship(s)))
            .filter(|id| !self.lies_dead(*id))
            .collect();
        self.ai.player_jumped = !fresh.is_empty();
        // Б2 — до переноса ушедших в гипер, суток прочих звёзд и скриптов: банк,
        // пропажа сданных узлов, новогодний подарок.
        if !still {
            self.bank_day();
            self.nodes_day();
            self.new_year_day();
        }
        self.transfer_hyper(&mut jumped);
        self.locked_takeoffs_end();
        // Плёнка суток кончилась: коды дня у вошедших в дыру, экран перелёта и бой гипера, последние сутки гипера — до
        // суток галактики.
        self.player_travel_runs();
        // Сутки события текстового квеста: деньги и `ext_…` он берёт до остальных суток галактики.
        self.tq_day();
        if still {
            self.hole_events(&holes_before, &pstars, &mut films);
            return self.stasis_end(day, films, &flight, &opened);
        }
        self.travel_jump_points(&pstars);
        // Особая услуга станции — вид 44: первый шаг конца суток звезды игрока (Б, до
        // Б1 — исследований в начале суток галактики), номер суток N ещё не увеличен.
        #[cfg(feature = "rngtrace")]
        crate::ai::rng::trace::ctx(20_001);
        stage("galaxy");
        self.special_ship_day();
        // Б2, после банка и подарка (выше): форсаж игрока снимается при износе двигателя.
        let burner_off = self.afterburner_day();
        brain.galaxy_start(self);
        let after_jump = (!fresh.is_empty()
            && self
                .ships
                .values()
                .filter(|s| self.is_player_ship(s))
                .count()
                == 1)
            .then(|| self.player_stars());
        let skip = match &after_jump {
            Some(stars) => stars,
            None if resting.is_empty() => &pstars,
            None => &resting,
        };
        if after_jump.is_some() && skip != &pstars {
            // Ко второму проходу по прежней звезде планеты уже завершили её первые сутки.
            for &sid in pstars.iter().filter(|s| !turned.contains(s)) {
                self.turn_orbits(sid);
            }
        }
        // У остальных звёзд до их суток считаем независимую физику сразу
        // для всей галактики. При одном потоке сохраняем обычный пошаговый путь.
        stage("orbits");
        let rest: Vec<_> = crate::ai::view::saved_star_order(self)
            .into_iter()
            .filter(|s| !skip.contains(s))
            .collect();
        stage("plan_stars");
        // В урезанные сутки решений нет, и готовить их незачем.
        if !rest.iter().all(|s| bare.contains(s)) {
            brain.plan_stars(self, &rest);
        }
        stage("orbits");
        // При двух потоках копирование траекторий дороже экономии
        // шагов. В этом случае пул работает над решениями звёзд.
        let forecasts = if rayon::current_num_threads() > 2 {
            crate::parallel::ordered(&rest, 3, |&sid| {
                self.stars
                    .get(&sid)
                    .into_iter()
                    .flat_map(|st| &st.asteroids)
                    .map(|a| crate::asteroid::Orbit::predict(a, STEPS_OTHER_STAR))
                    .collect::<Vec<_>>()
            })
        } else {
            Vec::new()
        };
        let mut forecasts = forecasts.into_iter();
        // Покинутая в эти сутки звезда считается дважды, как звезда игрока и как прочая: в одиночной
        // партии её второй раз проходит обход ниже, в сетевой обхода нет — только этот счёт.
        let now = self.player_stars();
        for &sid in pstars
            .iter()
            .filter(|s| skip.contains(s) && !now.contains(s))
        {
            self.presence_step(sid, false);
        }
        for sid in rest {
            self.presence_step(sid, now.contains(&sid));
            let mut audit = crate::star_audit::Snapshot::begin(self, brain, sid);
            #[cfg(feature = "rngtrace")]
            crate::ai::rng::trace::ctx(sid);
            // Вылет астероидов за диаметр карты — в начале суток звезды, до решений кораблей: наборы предложений
            // станций тянут тот же генератор звезды.
            stage("decisions");
            let short = bare.contains(&sid);
            if !short {
                // Новость — раньше вылета астероидов.
                self.star_news(sid);
                self.prepare_rocks(sid, None);
                // Положение кораблей — до решений, с конца списка: прилетевшие накануне решают уже
                // по новому.
                self.star_standings(sid);
                self.decide_observed(brain, sid, stage);
            }
            if let Some(a) = &mut audit {
                a.measure(self, brain, sid, "ai", false);
            }
            // Код состояний кораблей скриптов — в сутках кораблей ([`Brain::runs_scripts`]), без ИИ — после решений.
            stage("scripts");
            if !short {
                if !brain.runs_scripts() {
                    self.scripts_star(sid);
                }
                self.free_flights(brain, sid);
            }
            // Игрок, ушедший в гипер из своей звезды в эти сутки, в сутках звезды назначения не считается: его счётчик
            // гипера в сутки ухода не уменьшается; NPC, ушедшие из звезды игрока, теряют сутки сразу (615 из 632 пар).
            self.act_step(sid, 0, &[]);
            if let Some(a) = &mut audit {
                a.measure(self, brain, sid, "scripts", false);
            }
            #[cfg(feature = "rngtrace")]
            crate::ai::rng::trace::ctx(56_000 + sid);
            let (film, j) = self.run_star(
                brain,
                sid,
                reissue,
                &fresh,
                stage,
                forecasts.next().unwrap_or_default(),
            );
            films.entry(sid).or_insert(film);
            jumped.extend(j);
            if let Some(a) = &mut audit {
                a.measure(self, brain, sid, "motion_combat", false);
            }
            // Планеты звезды за её сутки уже прошли свой шаг орбиты: дела после движения (выход воинов из гарнизона в
            // хвосте планеты — взлёт с точкой от планеты) видят их новое место.
            self.turn_orbits(sid);
            stage("economy");
            self.star_battle(sid);
            self.terron_arrival(sid);
            #[cfg(feature = "rngtrace")]
            crate::ai::rng::trace::ctx(54_000 + sid);
            if short {
                self.land_flying(sid, |_| true);
            } else {
                brain.end_of_star(self, sid);
                #[cfg(feature = "rngtrace")]
                crate::ai::rng::trace::ctx(55_000 + sid);
                self.economy_star_with(sid, brain.planet_log());
            }
            // После суток планет положение пересчитывается ещё раз, затем награды за
            // освобождение.
            self.star_standings(sid);
            self.liberation_rewards(sid);
            if let Some(a) = &mut audit {
                a.measure(self, brain, sid, "economy", true);
            }
        }
        // Ушедшие в гипер переходят в списки звёзд назначения в конце дня.
        stage("settle");
        self.transfer_hyper(&mut jumped);
        self.player_global_runs();
        // Планеты звёзд, прошедших сутки выше, уже сдвинуты; здесь — подготовленные звёзды игроков (сутки их планет — в
        // подготовке).
        if skip == &pstars {
            for &sid in pstars.iter().filter(|s| !turned.contains(s)) {
                self.turn_orbits(sid);
            }
        }
        for p in self.players.values_mut() {
            p.ready = false;
            p.one_day = false;
            p.one_day_ready = false;
        }
        // Г5: код дня скриптов по порядку списка, до смены номера суток.
        #[cfg(feature = "rngtrace")]
        crate::ai::rng::trace::ctx(20_002);
        // Плёнка игрока уже снята: корабли, снаряды и предметы кода дня встают в первый кадр её хвоста, звуков и эффектов в
        // ней нет.
        self.film_step = crate::scripts::script_player(self)
            .and_then(|id| self.ships.get(&id))
            .map(|s| s.star)
            .filter(|z| films.contains_key(z))
            .map(|z| (z, mv_film::TAIL_START));
        self.scripts_turn();
        if let Some((z, frame)) = self.film_step
            && let (Some(film), Some(st)) = (films.get_mut(&z), self.stars.get(&z))
        {
            for m in &st.missiles {
                if !film.missiles.iter().any(|x| x.id == m.id) {
                    let (_, track) = crate::missiles::finish(
                        vec![crate::missiles::Flight::new(m.clone(), frame)],
                        &[],
                        |m| self.missile_track(m),
                    );
                    film.missiles.extend(track);
                }
            }
        }
        self.film_step = None;
        self.film_fx_out(&mut films);
        // Заряд маяков игроков +1.
        self.beacons_day();
        // Что код суток сделал с деньгами игрока, квест в его сутках уже не увидит.
        self.tq_day_scripts();
        self.day += 1;
        // Событие гибели прошлого дня для экрана уже не «сегодняшнее»: разбитый кодом дня Г5 погибнет завтра с общим
        // текстом.
        for p in self.players.values() {
            if let Some(s) = self.ships.get_mut(&p.ship) {
                s.ai.death_cause = 0;
            }
        }
        // Г6: появление станций, номер суток уже N+1.
        #[cfg(feature = "rngtrace")]
        crate::ai::rng::trace::ctx(20_003);
        self.ruins_day();
        self.recount_ship_types();
        self.recount_quest_ships();
        // Г7: квоты флагманов и событие «военная база летит к врагу», номер суток уже N+1.
        self.wb_galaxy_day();
        // Показатели рейнджеров: капитал, затем сила.
        self.recount_capital();
        self.recount_strength();
        self.recount_rating();
        // Новости старше 30 суток удаляются в конце суток галактики, когда номер дня уже N+1.
        self.ai.drop_old_news(self.day);
        // Журнал скриптов копируется с каждым снимком мира: старые строки уже в журнале сервера.
        self.script_log.trim();
        // Границы цен галактики пересчитываются, когда номер дня становится кратен 365.
        if self.day.is_multiple_of(365) {
            self.price_bounds_day = self.day;
            self.price_bounds_loaded = false;
        }
        // Счётчики окликов игроков — конец суток галактики.
        self.hail_day_end();
        // Летевшие с военной базой: база пришла — разговор прилёта.
        self.wb_ride_day();
        // Дроны с «вернись», дошедшие до хозяина, — в его трюм: конец суток звезды, планеты уже на
        // новых местах. У севшего игрока подготовки звезды нет, и дрон ждал бы взлёта.
        for z in self.player_stars() {
            // Код упаковки — ещё сутки звезды, после «начала хвоста»: звук и эффект — на кадре 203.
            if filmed.contains(&z) {
                self.filming = Some((z, true));
                self.film_step = Some((z, mv_film::TAIL_START + 1));
            }
            self.drones_return(z);
            (self.filming, self.film_step) = (None, None);
        }
        self.film_fx_out(&mut films);
        self.two_artefactors = false;
        let solo = self.solo_star();
        self.scripts_before_health(|_| true);
        self.prepared.clear();
        if solo.is_none() {
            self.renew_jump_points();
        }
        for sid in self.player_stars() {
            if Some(sid) == solo || self.ai.no_prepare || self.ai.prerun {
                continue;
            }
            #[cfg(feature = "rngtrace")]
            crate::ai::rng::trace::ctx(30_000 + sid);
            self.prepare_star(brain, sid, films.get_mut(&sid));
        }
        brain.end_of_day(self);
        #[cfg(feature = "rngtrace")]
        crate::ai::rng::trace::ctx(20_004);
        self.hole_events(&holes_before, &pstars, &mut films);
        self.hole_mid_star = None;
        // Карьеры, сроки и сообщения заданий у людей сейва, пока партия пуста; у игроков партии — в их сутках
        // ([`Self::player_day`]).
        self.idle_people_day();
        self.own_news_day();
        // Программы на доминаторах: снятие по сроку, «абсолютное оружие».
        self.dom_programs_day();
        // Записи предметов в космосе — только у лежащих в звёздах и летящих к своему месту.
        if !self.ai.space_gear.is_empty() {
            let here: std::collections::BTreeSet<u32> = self
                .stars
                .values()
                .flat_map(|st| {
                    let flying = st.ai.flying.iter().map(|i| i.id);
                    st.items.iter().map(|i| i.id).chain(flying)
                })
                .collect();
            self.ai.space_gear.retain(|id, _| here.contains(id));
        }
        self.drop_lost_drones();
        // Продолжать ли сутки без нажатий.
        self.flight_day(&flight, &films, &burner_off);
        // Звезда одного игрока: подготовка бывает, только когда плёнка доиграна и игра ждёт игрока в
        // обычном космосе. Перелёт продолжается — только решения кораблей (сутки планет — после движения следующих
        // суток, как у обычной звезды). На планете, у станции и в гипере нет и их: следующие сутки идут как у обычной
        // звезды (в t348p у сейвов 377 и 378 day_prepared = 0, рост планеты за сутки один).
        if let Some(sid) = solo.filter(|sid| self.player_in_open_space(*sid)) {
            if self.players.values().any(|p| p.auto) {
                self.star_news(sid);
                self.prepare_rocks(sid, films.get_mut(&sid));
                self.star_standings(sid);
                self.filming = Some((sid, true));
                self.two_artefactors = true;
                self.decide_unseen(brain, sid);
                self.two_artefactors = false;
                self.filming = None;
                self.prepared.push(sid);
                self.econ_after.push(sid);
            } else {
                self.prepare_star(brain, sid, films.get_mut(&sid));
            }
        }
        // Заявки скриптов за сутки. Автосейв перед квестом заявки — мир с законченными сутками.
        self.place_screens_day();
        self.autosave.day_end = true;
        self.requests_wait.clear();
        self.script_flow.in_day = false;
        self.script_requests();
        self.autosave.day_end = false;
        self.held_dialogs.clear();
        self.open_script_dialogs();
        // Окно оклика ИИ у игрока скриптов — разговором с третьим блоком.
        self.hail_talks_open();
        self.day_tail();
        self.shop_grids(&opened);
        self.day_result(day, films)
    }

    /// Планеты звезды `star` стоят (стазис): прежние скорости по орбитам — вернуть после шагов.
    fn stop_planets(&mut self, star: StarId) -> Vec<(PlanetId, f64)> {
        self.planets
            .values_mut()
            .filter(|p| p.star == star)
            .map(|p| (p.id, std::mem::take(&mut p.orbit_speed)))
            .collect()
    }

    fn stasis_end(
        &mut self,
        day: u32,
        mut films: BTreeMap<StarId, Film>,
        flight: &crate::flight::FlightStart,
        opened: &[(ShipId, StandPlace)],
    ) -> DayResult {
        self.two_artefactors = false;
        self.player_global_runs();
        self.film_fx_out(&mut films);
        for p in self.players.values_mut() {
            p.ready = false;
            p.one_day = false;
            p.one_day_ready = false;
        }
        self.prepared = self.player_stars();
        self.econ_after.clear();
        self.script_log.trim();
        self.flight_day(flight, &films, &[]);
        self.place_screens_day();
        self.autosave.day_end = true;
        self.requests_wait.clear();
        self.script_flow.in_day = false;
        self.script_requests();
        self.autosave.day_end = false;
        self.held_dialogs.clear();
        self.open_script_dialogs();
        self.hail_talks_open();
        self.day_tail();
        self.shop_grids(opened);
        self.day_result(day, films)
    }

    /// Звуки и эффекты кода, исполненного после суток звезды, — в её готовую плёнку.
    fn film_fx_out(&mut self, films: &mut BTreeMap<StarId, Film>) {
        for (z, fx) in std::mem::take(&mut self.film_fx) {
            if let Some(film) = films.get_mut(&z) {
                film.fx.push(fx)
            }
        }
    }

    /// Итог суток: плёнки с кораблями и предметами, которые скрипты добавили после шагов.
    fn day_result(&mut self, day: u32, mut films: BTreeMap<StarId, Film>) -> DayResult {
        let connections = std::mem::take(&mut self.connections);
        for ((z, id), from) in &connections {
            // Скрипт после движения ещё может поместить корабль в хвост плёнки.
            if *from >= mv_film::TAIL_START
                && let Some(f) = films.get_mut(z)
                && let Some(s) = self.ships.get(id)
            {
                f.ships.retain(|t| t.id != *id);
                f.ships.push(ShipTrack {
                    id: *id,
                    from: *from,
                    to: mv_film::TAIL_START.max(*from),
                    keys: vec![key_of(*from, &Plan::new(s).start)],
                });
            }
        }
        for (z, event) in std::mem::take(&mut self.script_takes) {
            if let Some(f) = films.get_mut(&z) {
                f.events.push(event);
            }
        }
        DayResult {
            day,
            films,
            fallen: std::mem::take(&mut self.film_items),
            connections,
        }
    }

    /// Планеты звезды проходят суточный шаг орбиты.
    fn turn_orbits(&mut self, star: StarId) {
        for p in self.planets.values_mut().filter(|p| p.star == star) {
            p.orbit_angle = (p.orbit_angle + p.orbit_speed).rem_euclid(360.0);
        }
    }

    /// Последние шаги суток, после заявок скриптов.
    pub(crate) fn day_tail(&mut self) {
        self.bridge_refresh();
        // Спасательные капсулы: доставка, пропажа.
        self.capsules_day_end();
        // Деньги игроков за сутки (бой, подбор) — в казну партии, кошельки по казне (`party.rs`).
        self.settle_accounts();
        // Достижения по состоянию (`achievements.rs`).
        self.ach_sweep();
        self.ach_sweep_day();
        // Экран системы: планеты и корабли уже приняли решения.
        // Одинаково для всех клиентов, независимо от показа анимации.
        self.finish_terron_transition();
    }

    /// Подготовка дня звезды игрока: сутки планет, решения кораблей и код состояний скриптов —
    /// сутки корабля целиком, проверка стыковок. Положение кораблей и награды здесь не пересчитываются.
    fn prepare_star(&mut self, brain: &mut dyn Brain, sid: StarId, film: Option<&mut Film>) {
        // Второй пересчёт присутствия — за сутки, после которых игра ждёт игрока в космосе.
        if self.player_in_open_space(sid) {
            self.presence_step(sid, true);
        }
        brain.end_of_star(self, sid);
        self.star_news(sid);
        self.economy_star_with(sid, brain.planet_log());
        self.prepare_rocks(sid, film);
        self.decide_unseen(brain, sid);
        if !brain.runs_scripts() {
            self.scripts_star(sid);
        }
        self.free_flights(brain, sid);
        let ids: Vec<ShipId> = self.ships.in_star(sid).map(|s| s.id).collect();
        self.drop_dead_teleports(&ids);
        self.docking_check(sid);
        self.prepared.push(sid);
    }

    fn decide_unseen(&mut self, brain: &mut dyn Brain, sid: StarId) {
        let today = i32::try_from(self.day).unwrap_or(i32::MAX);
        let bumped: Vec<ShipId> = self
            .ships
            .values_mut()
            .filter(|s| s.star == sid && s.ai.last_day < today && !s.human && s.player.is_none())
            .map(|s| {
                s.ai.no_player_days = s.ai.no_player_days.saturating_add(1);
                s.id
            })
            .collect();
        self.preparing = Some(sid);
        self.decide(brain, sid);
        // «Реплики по обстановке» — только в подготовке: в сутках продолженного перелёта их нет.
        if self.filming.is_none() {
            self.radio_greetings(sid);
        }
        self.preparing = None;
        // Не дошедшие до своих суток (вне решений звезды) получат прибавку в начале суток, как все; «увиденные» игроком
        // остаются со своим числом.
        let seen = self.player_in_open_space(sid);
        for id in bumped {
            if let Some(s) = self.ships.get_mut(&id)
                && s.ai.last_day < today
                && !(seen && crate::targets::in_space(s))
            {
                s.ai.no_player_days = s.ai.no_player_days.saturating_sub(1);
            }
        }
        // Корабли людей сейва, пока партия пуста (у игроков партии — [`Self::player_day`]): счётчик тоже растёт, хотя не
        // читается, — прибавка и последний день сразу. Там же — «дней в доке подряд»
        // (`regress_menu_A`: корабль 1 у станции — 299 → 301, дальше +1 в сутки).
        let questing = self.questing_ships();
        for s in self
            .ships
            .values_mut()
            .filter(|s| s.star == sid && s.ai.last_day < today && (s.human || s.player.is_some()))
        {
            // В обычном космосе счётчик обнуляют его же сутки (уже прошли на его месте списка).
            s.ai.no_player_days = if crate::targets::in_space(s) {
                0
            } else {
                s.ai.no_player_days.saturating_add(1)
            };
            s.stay_day(questing.contains(&s.id));
            s.ai.last_day = today;
        }
    }

    /// Проверка вылета перед решениями следующих суток.
    fn prepare_rocks(&mut self, sid: StarId, mut film: Option<&mut Film>) {
        let Some(st) = self.stars.get(&sid) else {
            return;
        };
        if st.asteroids.is_empty() {
            return;
        }
        let diameter = self.kept_diameter(st);
        let st = self.stars.get_mut(&sid).unwrap();
        let mut rng = crate::ai::rng::ShipRng(st.rng);
        for a in &mut st.asteroids {
            if crate::asteroid::outside(a.pos(), diameter) {
                a.respawn(&mut rng, diameter);
                // Как в RockDay::finish, последний кадр уже показывает возрождение.
                // После переноса тяг за экономику путь к этому моменту собран.
                if let Some(f) = film.as_deref_mut()
                    && let Some(path) = f.asteroids.iter_mut().find(|t| t.id == a.id)
                    && let Some(last) = path.keys.last_mut().filter(|k| k.frame == FRAMES - 1)
                {
                    let (x, y) = a.pos();
                    last.x = x as f32;
                    last.y = y as f32;
                }
            }
        }
        st.rng = rng.0;
    }

    /// Сутки игрока партии `sid`: раз за номер суток, на его месте в списке кораблей
    /// звезды — в подготовке, а без неё в сутках звезды; приказ — тот, что стоит сейчас. По порядку: счётчики, прибавка выхода двигателя, дроид и утечка бака, износ, спад боевых состояний,
    /// карьеры, задания, код скриптов, медполис и лицензия, здоровье, пересчёт скорости — с ней он и летит. `false` — эти сутки у него уже были.
    pub(crate) fn player_day(&mut self, sid: ShipId) -> bool {
        let today = i32::try_from(self.day).unwrap_or(i32::MAX);
        let quest = self.questing_ships().contains(&sid);
        let Some(s) = self.ships.get_mut(&sid).filter(|s| s.ai.last_day < today) else {
            return false;
        };
        s.ai.last_day = today;
        s.ai.no_player_days = s.ai.no_player_days.saturating_add(1);
        s.stay_day(quest);
        let two = self.two_artefactors || !crate::targets::in_space(s);
        let day_rule = std::mem::replace(&mut self.two_artefactors, two);
        // Перемирие кончается в начале суток на планете и в гипере — и у игрока.
        if s.planet.is_some() || s.hyper {
            s.ai.clear_truces();
        }
        self.engine_recovers(sid);
        self.player_droid_ship_day(sid);
        self.player_wear(sid);
        // Спад боевых состояний — до проверки, кто атакует.
        if let Some(mut s) = (self.ships.get(&sid))
            .filter(|s| !s.ai.effects.is_empty())
            .cloned()
        {
            self.decay_ship_effects(&mut s);
            self.ships.get_mut(&sid).expect("есть").ai.effects = s.ai.effects;
        }
        self.career_analysis(sid);
        self.quests_day(sid);
        self.player_script_days(sid);
        self.policy_day(sid);
        self.license_day(sid);
        self.health_ship_day(sid);
        if let Some(v) = self.ships.get(&sid).map(|s| self.day_speed(s))
            && let Some(s) = self.ships.get_mut(&sid)
        {
            s.speed = v;
        }
        self.two_artefactors = day_rule;
        true
    }

    /// Место игрока `id` в проходе кораблей его звезды: его сутки, в их конце корабли в обычном космосе «увидены» (у
    /// корабля человека из сейва, пока партия пуста, — только это).
    pub(crate) fn player_turn(&mut self, id: ShipId) {
        if !self.has_player_day(id) || self.player_day(id) {
            self.seen_by_player(id, true);
        }
    }

    /// Корабли, проходящие свои сутки в [`Self::player_day`]: игроков партии, а в предпрогоне новой игры, пока партии нет,
    /// — заведённого игрока.
    pub(crate) fn own_day_ships(&self) -> Vec<ShipId> {
        if self.ai.prerun && self.players.is_empty() {
            let people = self.ships.values().filter(|s| s.human);
            return people.map(|s| s.id).collect();
        }
        self.players.values().map(|p| p.ship).collect()
    }

    /// Корабль `id` проходит свои сутки в [`Self::player_day`].
    pub(crate) fn has_player_day(&self, id: ShipId) -> bool {
        self.players.values().any(|p| p.ship == id)
            || (self.ai.prerun
                && self.players.is_empty()
                && self.ships.get(&id).is_some_and(|s| s.human))
    }

    /// Игрок корабля `id` «взлетел» под замком приказов, и сутки идут как при взлёте ([`crate::Player::locked_takeoff`]).
    pub(crate) fn locked_takeoff(&self, id: ShipId) -> bool {
        (self.players.values()).any(|p| p.ship == id && p.locked_takeoff)
    }

    /// «Взлёт» от станции под замком приказов: товар временного магазина возвращён месту до запуска со входом 1, и открытие
    /// станции после плёнки — снова «первое». У необитаемой планеты этого шага нет.
    fn locked_goods_back(&mut self, id: ShipId) {
        if self.ships.get(&id).is_some_and(|s| s.docked.is_some())
            && let Some(p) = (self.players.values_mut()).find(|p| p.ship == id && p.locked_takeoff)
        {
            (p.visited, p.shop_seen, p.shop_left) = (None, None, None);
        }
    }

    /// Плёнка «взлёта» под замком кончилась, корабль на месте: у стоящего на необитаемой планете — износ двигателя, как за
    /// посадку, с тягой.
    fn locked_takeoffs_end(&mut self) {
        let locked = self.players.values_mut().filter(|p| p.locked_takeoff);
        let ships: Vec<ShipId> = locked
            .map(|p| {
                p.locked_takeoff = false;
                p.ship
            })
            .collect();
        for id in ships {
            if let Some(p) = self.ships.get(&id).and_then(|s| s.planet) {
                self.wear_landing(id, p);
            }
        }
    }

    /// Урезанные сутки звезды в предпрогоне новой игры: у прочих звёзд — в номере 0, у
    /// звезды игрока — в номере 1. Нет новостей, перерождения астероидов, «дней без порождения», положений в начале суток,
    /// суток кораблей и планет; остаются присутствие, коды шагов, движение и бой, конец суток звезды.
    fn bare_day(&self, star: StarId) -> bool {
        self.ai.prerun
            && match self.day {
                0 => true,
                1 => self.player_stars().contains(&star),
                _ => false,
            }
    }

    /// Пишется ли плёнка суток звезды `star`: это звезда игрока (200 шагов), и
    /// игрок в обычном космосе, либо взлетает, либо в гипере остались последние сутки. На стоянке и в прочем гипере —
    /// те же 200 шагов без записи: выстрелы не раскладываются, расталкивания нет, дыры посреди суток не снимаются.
    /// Партия — хватает одного такого игрока звезды. В самих сутках ответ тот же, что в их начале.
    pub(crate) fn star_films(&self, star: StarId) -> bool {
        if let Some((_, on)) = self.filming.filter(|f| f.0 == star) {
            return on;
        }
        self.steps_of(star) == STEPS_PLAYER_STAR
            && self.ships.in_star(star).any(|s| {
                self.is_player_ship(s)
                    && if s.hyper {
                        s.order.state & 0xFFFF <= 1
                    } else {
                        crate::targets::in_space(s)
                            || s.order.kind == OrderKind::TakeOff
                            || self.locked_takeoff(s.id)
                    }
            })
    }

    /// Экран перелёта: пока игрок летит в гипере или со станцией,
    /// каждые сутки, после суток его звезды, пути кораблей прежней и новой его звезды строятся заново — у прыгающих
    /// меняется точка приказа. `before` — звёзды игроков в начале суток.
    fn travel_jump_points(&mut self, before: &[StarId]) {
        let flies = |s: &Ship| {
            s.hyper
                || (s.docked.and_then(|b| self.ships.get(&b)))
                    .is_some_and(|b| b.hyper || b.order.kind == OrderKind::Teleport)
        };
        let party: Vec<&Ship> = (self.players.values())
            .filter_map(|p| self.ships.get(&p.ship))
            .collect();
        let mut stars: Vec<StarId> = Vec::new();
        for s in party.iter().filter(|s| flies(s)) {
            stars.push(s.star);
            if before.contains(&s.from_star) {
                stars.push(s.from_star);
            }
        }
        stars.sort_unstable();
        stars.dedup();
        let ids: Vec<ShipId> = (stars.iter())
            .flat_map(|z| self.ships.in_star(*z).map(|s| s.id))
            .collect();
        for id in ids {
            self.renew_jump_point(id);
        }
    }

    /// Точка приказа прыжка у игроков — по пути, построенному после суток.
    fn renew_jump_points(&mut self) {
        for id in self.players.values().map(|p| p.ship).collect::<Vec<_>>() {
            self.renew_jump_point(id);
        }
    }

    /// Построение пути меняет точку приказа прыжка: [`World::jump_point`] — в приказ.
    pub(crate) fn renew_jump_point(&mut self, id: ShipId) {
        if let Some(p) = self.ships.get(&id).and_then(|s| self.jump_point(s))
            && let Some(s) = self.ships.get_mut(&id)
        {
            (s.order.x, s.order.y) = p;
        }
    }

    fn solo_star(&self) -> Option<StarId> {
        let mut alive = self.players.values().filter(|p| p.dead.is_none());
        let p = alive.next()?;
        if alive.next().is_some() {
            return None;
        }
        self.ships.get(&p.ship).map(|s| s.star)
    }

    /// Решения кораблей звезды и приказы; цели орудий корабли назначают в самих решениях, оставшимся — проход после них.
    fn decide(&mut self, brain: &mut dyn Brain, sid: StarId) {
        self.decide_observed(brain, sid, &mut |_| {});
    }

    fn decide_observed(
        &mut self,
        brain: &mut dyn Brain,
        sid: StarId,
        stage: &mut dyn FnMut(&'static str),
    ) {
        self.ai.aimed.clear();
        // Разбор активности NPC-рейнджеров, которых не ведёт дерево решений.
        self.careers_star(sid, brain.runs_scripts());
        // Ответы маскировки игроков для решений звезды (событие 17, `cloak.rs`).
        self.chameleon_events(sid, None);
        // Боссы под управлением скрипта: сутки скрипта до своей логики.
        stage("bosses");
        if !brain.runs_scripts() {
            self.scripts_bosses(sid);
        }
        stage("orders");
        let (orders, stations_done) = brain.decide_star_in_day(self, sid);
        for (id, order) in orders {
            self.give_order(id, order);
        }
        // Обработчик решений без общего прохода кораблей: сутки игроков звезды — здесь (прошедшие не повторяются).
        let mut heroes: Vec<(u32, ShipId)> = (self.ships.in_star(sid))
            .filter(|s| self.has_player_day(s.id) || (self.players.is_empty() && s.human))
            .map(|s| (s.list_pos, s.id))
            .collect();
        heroes.sort_unstable();
        for (_, id) in heroes.into_iter().rev() {
            self.player_turn(id);
        }
        // Если обработчик решений не провёл сутки станций, считаем их отдельно до боя.
        #[cfg(feature = "rngtrace")]
        crate::ai::rng::trace::ctx(51_000 + sid);
        stage("stations");
        if !stations_done {
            self.station_turns(sid);
        }
        // Боевые состояния: сброс вне обычного космоса и спад за сутки — после ремонта дроидом
        // общей части суток (блок дроида читается там).
        if !brain.handles_ship_effects() {
            self.other_ship_effects(sid, &Default::default());
        }
        // Сутки дронов-транклюкаторов: ИИ провёл их на месте списка звезды.
        if !brain.runs_scripts() {
            self.drones_day(sid);
        }
        // Конец суток станций: «лететь к звезде» — телепорт в день вылета, уход в те же сутки.
        self.stations_day(sid);
        #[cfg(feature = "rngtrace")]
        crate::ai::rng::trace::ctx(53_000 + sid);
        stage("after");
        if brain.assigns_targets() {
            stage("targets");
            self.assign_targets(sid);
        }
        // Напарники: дни контракта, штраф лидерства, уход.
        stage("partners");
        self.partners_day_after(sid, brain.releases_partners());
        // Флагманы: приток энергии.
        self.flagships_energy(sid);
    }

    /// Дочитать очередь решений старого сохранения. Обычный `ShipFreeFlight`
    /// выполняет решение по месту вызова в коде состояния.
    fn free_flights(&mut self, brain: &mut dyn Brain, sid: StarId) {
        let ships = std::mem::take(&mut self.ai.free_flight);
        if ships.is_empty() {
            return;
        }
        #[cfg(feature = "starstats")]
        crate::starstats::record(self, sid, |c| c.deferred += 1);
        self.ai.decide_only = Some(ships);
        for (id, order) in brain.decide_star(self, sid) {
            self.give_order(id, order);
        }
        self.ai.decide_only = None;
    }

    /// Звёзды игроков: звезда корабля каждого игрока, в том числе идущего в
    /// гипере (он числится в звезде назначения). Вошедший в партию — корабль с игроком; пока партия пуста — корабли
    /// людей слепка (`human`). Решения ИИ и сутки планет таких звёзд считаются в подготовке дня.
    /// Конец суток игрока `id`, стоящего в обычном космосе: у кораблей звезды в обычном космосе «дней без игрока» := 0. Корабли живут с последнего в списке: кто стоит после игрока, решил ещё со
    /// старым счётчиком, кто раньше — решит с 1. `counted` — прибавка этих суток у
    /// всех уже стоит, и тем, кто ещё не ходил, она возвращается.
    fn seen_by_player(&mut self, id: ShipId, counted: bool) {
        let Some((star, place)) = (self.ships.get(&id))
            .filter(|s| crate::targets::in_space(s))
            .map(|s| (s.star, s.list_pos))
        else {
            return;
        };
        for id in self.ships.ids_in(star).iter() {
            if crate::targets::in_space(&self.ships[id]) {
                let s = self.ships.get_mut(id).unwrap();
                s.ai.no_player_days = u16::from(counted && s.list_pos < place);
            }
        }
    }

    /// Игрок партии в обычном космосе звезды `star`.
    pub fn player_in_open_space(&self, star: StarId) -> bool {
        self.ships
            .in_star(star)
            .any(|s| self.is_player_ship(s) && s.planet.is_none() && s.docked.is_none() && !s.hyper)
    }

    pub fn player_stars(&self) -> Vec<StarId> {
        let idle = self.players.is_empty();
        let mut v: Vec<StarId> = self
            .ships
            .values()
            .filter(|s| s.player.is_some() || (idle && s.human))
            .map(|s| s.star)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Номер игрока корабля — порядок событий нескольких игроков.
    fn player_number(&self, id: ShipId) -> u64 {
        (self.players.iter())
            .find(|(_, p)| p.ship == id)
            .map_or(0, |(k, _)| u64::from(*k))
    }

    /// События перелёта игроков между сутками их звёзд и сутками галактики, по номерам игроков:
    /// - вошёл в чёрную дыру — коды дня скриптов;
    /// - ушёл в прыжок или в дыру (экран перелёта или бой гипера) — запуск со входом 2, якорь — звезда назначения:
    ///   корабль уже перенесён в её список;
    /// - остались последние сутки гипера (остаток 1) — чистка просроченных сообщений и вход 3. Летящий со станцией — по
    ///   своему числу приказа, каждые сутки, пока станция не пришла.
    fn player_travel_runs(&mut self) {
        let (mut out, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.ai.global_runs)
            .into_iter()
            .partition(|r| r.2 == 2);
        self.ai.global_runs = rest;
        out.sort_by_key(|r| self.player_number(r.0));
        for (id, _, entry) in out {
            let Some((star, hole)) =
                (self.ships.get(&id)).map(|s| (s.star, s.order.kind == OrderKind::Hole))
            else {
                continue;
            };
            if hole {
                self.player_scripts_turn(id);
                self.order_over_hole(id);
            }
            self.player_launch(id, star, entry, None);
        }
        let mut last: Vec<ShipId> = (self.ships.values())
            .filter(|s| self.is_player_ship(s) && s.order.state & 0xFFFF == 1)
            .filter(|s| {
                let own = s.hyper && matches!(s.order.kind, OrderKind::Jump | OrderKind::Teleport);
                let (base, _) = s.ai.wb_ride;
                let riding = base != 0
                    && s.docked == Some(base)
                    && (self.ships.get(&base))
                        .is_some_and(|b| b.hyper || b.order.kind == OrderKind::Teleport);
                own || riding
            })
            .map(|s| s.id)
            .collect();
        last.sort_by_key(|id| self.player_number(*id));
        for id in last {
            let Some(star) = self.ships.get(&id).map(|s| s.star) else {
                continue;
            };
            self.clean_messages(id);
            self.player_launch(id, star, 3, None);
        }
    }

    /// Глобальные запуски при посадке игроков: игроки — по
    /// порядку номеров. Запуски перелёта — [`World::player_travel_runs`].
    fn player_global_runs(&mut self) {
        let mut runs = std::mem::take(&mut self.ai.global_runs);
        runs.sort_by_key(|&(id, _, entry)| (self.player_number(id), entry));
        for (id, star, entry) in runs {
            if entry == 0 {
                self.mark_visit(id);
            }
            self.player_launch(id, star, entry, None);
            // Первое открытие места: чистка сообщений сразу после запуска.
            if entry == 0 {
                self.clean_messages(id);
            }
        }
    }

    /// Место корабля `sid` игрок уже открыл; `false` — открывал раньше.
    pub(crate) fn mark_visit(&mut self, sid: ShipId) -> bool {
        let Some(place) = self.ships.get(&sid).map(|s| (s.planet, s.docked)) else {
            return false;
        };
        self.players
            .values_mut()
            .find(|p| p.ship == sid)
            .is_some_and(|p| p.visited.replace(place) != Some(place))
    }

    /// Игрок стоит на планете, чей экран ещё не открывал: открытие будет «первым» ([`World::first_visit_launch`]).
    pub fn planet_unseen(&self, player: PlayerId) -> bool {
        self.players
            .get(&player)
            .and_then(|p| Some((p.visited, self.ships.get(&p.ship)?)))
            .is_some_and(|(seen, s)| s.planet.is_some() && seen != Some((s.planet, s.docked)))
    }

    /// Экран планеты, правительства или станции: первое открытие после посадки — глобальный запуск со входом 0, следующие его не повторяют. Обычно он уже прошёл в сутки посадки; здесь — для
    /// места, где игрок стоял с начала партии или с загрузки сейва. Зовут: экран планеты (`Command::Form`),
    /// правительство и разговор станции; магазин строит только сетку. Закрытие магазина сетку снимает, и открытие снова
    /// «первое»; команда экрана приходит и раньше сообщения о закрытии магазина — тогда закрывает она сама.
    pub(crate) fn first_visit_launch(&mut self, sid: ShipId, skip: Option<&str>) {
        self.shop_closed(sid);
        self.shop_left_for(sid, false);
        if self.mark_visit(sid) {
            self.player_launch(sid, self.ships[&sid].star, 0, skip);
            // Сразу после запуска — чистка сообщений.
            self.clean_messages(sid);
            // Вместе с запуском строится сетка магазина места.
            let _ = self.shop_open(sid);
        }
    }

    /// Корабль игрока, погибшего и ещё не вернувшегося.
    pub(crate) fn lies_dead(&self, id: ShipId) -> bool {
        self.players
            .values()
            .any(|p| p.ship == id && p.dead.is_some())
    }

    /// Перенос ушедших в гипер в списки звёзд назначения; вместе с ним — перенос Келлера в звезду цели миссии.
    /// Пристыкованные к ушедшему переходят вместе с ним, по цепочке, и остаются пристыкованными ([`World::move_to_star`]).
    /// Сбитый в сутки прыжка никуда не летит: он уже стоит на месте воскрешения.
    pub(crate) fn transfer_hyper(&mut self, jumped: &mut Vec<(ShipId, StarId)>) {
        for (id, to) in jumped.drain(..) {
            if self.lies_dead(id) {
                continue;
            }
            let Some(from) = self.ships.get(&id).map(|s| s.star) else {
                continue;
            };
            let docked = self.riders(from, id);
            // Отлёт вместе со станцией снимает сетку магазина: открытие станции после прибытия — снова «первое».
            for p in self
                .players
                .values_mut()
                .filter(|p| docked.contains(&p.ship))
            {
                (p.visited, p.shop_seen, p.shop_left) = (None, None, None);
            }
            self.move_to_star(id, to);
        }
        crate::ai::keller::transfer(self);
    }

    /// Пристыкованные к `host` корабли списка звезды `star` в порядке переноса вместе с ним: от последнего в списке к первому, сразу за каждым — так же
    /// пристыкованные к нему самому.
    pub(crate) fn riders(&self, star: StarId, host: ShipId) -> Vec<ShipId> {
        let mut here: Vec<(u32, ShipId, ShipId)> = (self.ships.in_star(star))
            .filter_map(|s| Some((s.list_pos, s.id, s.docked?)))
            .collect();
        here.sort_unstable();
        let mut out = Vec::new();
        let mut stack = vec![host];
        while let Some(h) = stack.pop() {
            if h != host {
                out.push(h);
            }
            for &(_, id, _) in here.iter().filter(|x| x.2 == h) {
                if id != host && !out.contains(&id) {
                    stack.push(id);
                }
            }
        }
        out
    }

    /// Корабль `id` встаёт в конец списка звезды `to`, за ним — пристыкованные к нему ([`World::riders`]). Звезда другая —
    /// прежняя становится источником у каждого.
    pub(crate) fn move_to_star(&mut self, id: ShipId, to: StarId) {
        let Some(from) = self.ships.get(&id).map(|s| s.star) else {
            return;
        };
        let riders = self.riders(from, id);
        for sid in std::iter::once(id).chain(riders) {
            let pos = self.next_list_pos;
            if let Some(s) = self.ships.get_mut(&sid) {
                if s.star != to {
                    s.from_star = s.star;
                }
                s.star = to;
                s.list_pos = pos;
                self.next_list_pos += 1;
            }
        }
    }

    /// Снятие дыр посреди суток звезды сюжетного игрока: на шаге `шагов div 4`;
    /// входы в дыры — из событий плёнки. Снятая дыра закрывается в плёнке на этом кадре.
    fn holes_mid_day(
        &mut self,
        sid: StarId,
        steps: usize,
        start: &BTreeMap<u32, (i32, i32)>,
        events: &mut Vec<Event>,
    ) {
        let qf = frame_of(steps / 4, steps);
        let entered: Vec<u32> = events
            .iter()
            .filter_map(|e| match &e.kind {
                EventKind::HoleIn { hole, .. } => Some(*hole),
                _ => None,
            })
            .collect();
        let points: BTreeMap<u32, Vec<(f64, f64)>> = start
            .keys()
            .filter_map(|id| self.holes.get(id).map(|h| (*id, h.points_in(sid))))
            .collect();
        for (hole, kind) in crate::ai::keller::drop_holes_mid(self, start, &entered) {
            for &(x, y) in points.get(&hole).into_iter().flatten() {
                events.push(Event {
                    frame: qf,
                    kind: EventKind::HoleClosed {
                        hole,
                        kind,
                        at: (x as f32, y as f32),
                    },
                });
            }
        }
    }

    /// Корабль ушёл в дыру: дыра вида 1 становится израсходованной (вид 3); игрок, ушедший в
    /// дыру миссии, когда Келлер погиб или в гипере при состоянии 5, — день дыры := N − 11 (её скоро снимут).
    fn hole_entered(&mut self, hole: u32, ship: ShipId) {
        let player = self
            .ships
            .get(&ship)
            .is_some_and(|s| self.is_player_ship(s));
        // Игрок в дыре — заявка на бой аркады: из звезды отправления в звезду выхода.
        if player && let Some(h) = self.holes.get(&hole) {
            let from = self.ships[&ship].star;
            let to = h.star(1 - h.side_in(from));
            self.arcade_hole(ship, hole, from, to);
        }
        let off = crate::ai::keller::keller_id(self)
            .is_none_or(|k| self.ships[&k].hyper && self.ai.keller_state == 5);
        let day = self.day as i32;
        if let Some(h) = self.holes.get_mut(&hole) {
            if h.kind == 1 {
                h.kind = 3;
            } else if h.kind == crate::ai::keller::MISSION_HOLE && player && off {
                h.day = day - self.rules.balance.voyage.age;
            }
        }
    }

    /// Точки дыр по звёздам: (звезда, дыра, точка) → вид.
    fn hole_marks(&self) -> BTreeMap<(StarId, u32, (u32, u32)), i32> {
        let mut m = BTreeMap::new();
        for h in self.holes.values() {
            for star in [h.star1, h.star2] {
                for (x, y) in h.points_in(star) {
                    let at = ((x as f32).to_bits(), (y as f32).to_bits());
                    m.insert((star, h.id, at), h.kind);
                }
            }
        }
        m
    }

    /// Дыра `id` создана скриптом, субпорталом или с карты галактики — показать её игрокам. Плёнка звезды одного из концов пишется ([`World::film_stars`]) — дыра в ней с кадра 0,
    /// где бы ни был игрок; после начала движения — в точке первого конца. Игроку, который в обычном космосе звезды без
    /// плёнки, — при ближайшем открытии экрана системы или после разговора: событие клиенту.
    pub(crate) fn hole_made(&mut self, id: u32) {
        let Some(h) = self.holes.get(&id) else {
            return;
        };
        let (ends, first) = ([h.star1, h.star2], (h.x1, h.y1));
        let here: Vec<(ShipId, StarId)> = self
            .ships
            .values()
            .filter(|s| self.is_player_ship(s) && !s.hyper && ends.contains(&s.star))
            .map(|s| (s.id, s.star))
            .collect();
        let films: std::collections::BTreeSet<StarId> = (here.iter().map(|x| x.1))
            .filter(|z| self.film_stars.contains(z))
            .collect();
        for &z in &films {
            let moving = self.film_step.is_some_and(|(s, k)| s == z && k > 0);
            self.holes_film.push((id, z, moving.then_some(first)));
        }
        for (sid, z) in here {
            let s = &self.ships[&sid];
            if s.planet.is_none() && s.docked.is_none() && !films.contains(&z) {
                self.script_ui
                    .push((sid, crate::modal::ScriptUi::HoleMade { hole: id }));
            }
        }
    }

    /// События плёнки об открытии и закрытии дыр за сутки: сравнение с началом суток. В звезде игрока дыры меняются
    /// после её плёнки (подготовка следующего дня, снятие старых дыр в делах галактики) — событие на последнем кадре;
    /// в остальных звёздах — до движения, на кадре 0. Созданная кодом посреди плёнки — с кадра 0 ([`World::holes_film`]).
    fn hole_events(
        &self,
        before: &BTreeMap<(StarId, u32, (u32, u32)), i32>,
        pstars: &[StarId],
        films: &mut BTreeMap<StarId, Film>,
    ) {
        let after = self.hole_marks();
        let at = |p: &(u32, u32)| (f32::from_bits(p.0), f32::from_bits(p.1));
        let frame = |star: StarId| {
            if pstars.contains(&star) {
                FRAMES - 1
            } else {
                0
            }
        };
        let mut push = |star: StarId, frame: u16, kind: EventKind| {
            if let Some(f) = films.get_mut(&star) {
                f.events.push(Event { frame, kind });
            }
        };
        for (&(star, hole, p), &kind) in &after {
            if !before.contains_key(&(star, hole, p)) {
                let filmed = self
                    .holes_film
                    .iter()
                    .find(|x| (x.0, x.1) == (hole, star))
                    .map(|x| x.2.map_or(at(&p), |q| (q.0 as f32, q.1 as f32)));
                let frame = if filmed.is_some() { 0 } else { frame(star) };
                let at = filmed.unwrap_or(at(&p));
                push(star, frame, EventKind::HoleOpened { hole, kind, at });
            }
        }
        for (&(star, hole, p), &kind) in before {
            // Снятая посреди суток звезды сюжетного игрока — событие уже в её плёнке.
            let mid = self.hole_mid_star == Some(star) && self.holes_mid.contains(&hole);
            if !after.contains_key(&(star, hole, p)) && !mid {
                let at = at(&p);
                push(star, frame(star), EventKind::HoleClosed { hole, kind, at });
            }
        }
        for f in films.values_mut() {
            f.events.sort_by_key(|e| e.frame);
        }
    }

    /// Корабль игрока: вошедшего в партию, а пока партия пуста — корабль человека из сейва.
    pub fn is_player_ship(&self, s: &Ship) -> bool {
        s.player.is_some() || (self.players.is_empty() && s.human)
    }

    /// Привязка корабля в сводном списке сценариев.
    /// Игрок может числиться у нескольких скриптов без привязки.
    pub(crate) fn script_bound(&self, s: &Ship) -> bool {
        !self.is_player_ship(s) && self.ai.script_ships.iter().any(|b| b.ship == s.id)
    }

    /// Урон `dmg` стрелка `shooter` цели `target` с отладочным множителем партии [`World::dev_damage`]: стрелок — корабль партии, цель — нет, урон меньше 100 000 — ×K, не больше 10⁶; иначе как есть.
    pub(crate) fn dev_scaled(&self, shooter: ShipId, target: ShipId, dmg: i32) -> i32 {
        let k = self.dev_damage;
        let party = |id: ShipId| self.ships.get(&id).is_some_and(|s| self.is_player_ship(s));
        if k <= 1 || dmg <= 0 || dmg >= 100_000 || !party(shooter) || party(target) {
            return dmg;
        }
        (i64::from(dmg) * i64::from(k)).min(1_000_000) as i32
    }

    /// Сколько шагов в дне звезды: 200, если в ней есть корабль вошедшего в партию игрока, иначе 50. Пока никто не
    /// вошёл, 200 шагов у звёзд кораблей людей сейва.
    pub fn steps_of(&self, star: StarId) -> usize {
        // В одиночном перелёте система назначения уже ведёт сутки игрока
        // (t348p, путь прихода — 299,5, а не 294,25 единицы).
        // В сети в сутки прихода тоже пишется плёнка, даже если иных игроков здесь нет.
        let solo = self.players.len() == 1;
        let network = self.players.len() > 1;
        let player_here = self.ships.in_star(star).any(|s| {
            (!s.hyper || solo || network && s.order.state & 0xFFFF <= 1) && self.is_player_ship(s)
        });
        if player_here {
            STEPS_PLAYER_STAR
        } else {
            STEPS_OTHER_STAR
        }
    }

    /// Взлёт при выдаче приказа: положение корабля, курс и точка выбираются по зернам и номеру дня. `others` — курсы кораблей, уже взлетающих оттуда же. Возвращает курс; `None` — взлёт не
    /// выдан, поля не писаны: корабль не на планете и не у станции или скорость не больше 0.
    fn set_takeoff(&mut self, id: ShipId, others: &[f64]) -> Option<f64> {
        let s = self.ships.get(&id)?;
        if self.day_speed(s) <= 0.0 {
            return None;
        }
        let (pos, h, d) = self.takeoff_choice(s, others)?;
        let s = self.ships.get_mut(&id)?;
        // «Последняя планета посадки» := планета, с которой корабль взлетает. У доминаторов её
        // нет: в сейвах `regress_menu_A` 303 и `r007tape_A` 341 — 0 у 440 из 440 и 424 из 424, у меток 1–4 — не 0 у всех.
        if let Some(p) = s
            .planet
            .filter(|_| s.look.label != crate::ai::view::LABEL_DOMINATOR)
        {
            s.ai.last_planet = p;
        }
        // «Последняя станция» рейнджера := станция, от которой он отстыковывается (сейвы обеих партий: 22 из 22 взлётов
        // рейнджеров со станции; у пиратов поле не меняется — 28 из 28; `regress_menu_A` 301: рейнджер 36 от станции 719).
        if s.look.label == crate::ai::view::LABEL_RANGER
            && let Some(st) = s.docked
        {
            s.ai.last_station = st;
        }
        s.x = pos.0;
        s.y = pos.1;
        s.angle = h;
        s.order = Order {
            kind: OrderKind::TakeOff,
            state: s.order.state,
            obj: 0,
            x: d.0,
            y: d.1,
        };
        Some(h)
    }

    /// Курсы кораблей, уже взлетающих с той же планеты или станции, что и `id`.
    fn takeoff_neighbours(&self, id: ShipId) -> Vec<f64> {
        let Some(me) = self.ships.get(&id) else {
            return Vec::new();
        };
        self.ships
            .values()
            .filter(|o| {
                o.id != id
                    && o.order.kind == OrderKind::TakeOff
                    && match (me.planet, o.planet) {
                        (Some(a), Some(b)) => a == b,
                        (None, None) => me.docked.is_some() && me.docked == o.docked,
                        _ => false,
                    }
            })
            .map(|o| o.angle)
            .collect()
    }

    /// Приказ функции скрипта: замок `OrderLock` снимается на
    /// время вызова и возвращается. Полёт, прыжок, посадка, взлёт и «в дыру» при последней посчитанной скорости ≤ 0, а
    /// взлёт и у корабля в космосе не ставятся, но прежний приказ и «абсолютный» снимают.
    pub(crate) fn give_order_unlocked(&mut self, id: ShipId, order: Order) -> bool {
        use OrderKind::{Fly, Hole, Jump, Land, TakeOff};
        let lock = |w: &mut World, v: u8| {
            (w.ships.get_mut(&id)).map_or(0, |s| std::mem::replace(&mut s.ai.script_absolute, v))
        };
        let saved = lock(self, 0);
        let moves = matches!(order.kind, Fly | Jump | Land | TakeOff | Hole);
        let still = moves && self.ships.get(&id).is_some_and(|s| s.speed <= 0.0);
        let ok = !still && self.give_order(id, order);
        if moves
            && !ok
            && let Some(s) = self.ships.get_mut(&id)
        {
            s.order = Order {
                state: s.order.state,
                ..Order::none()
            };
            s.ai.absolute = false;
        }
        lock(self, saved);
        ok
    }

    /// Выдать приказ кораблю — общий путь для команд игроков и ИИ. Взлёту и прыжку приказ добавляет точку и
    /// состояние; приказ движения снимает стыковку. Возвращает `false`, если выдать нечему или корабль под замком
    /// приказов скрипта: под ним отказывают все приказы, «нет приказа» тоже. Прыжок в дыру замка
    /// не проверяет, только скорость.
    pub fn give_order(&mut self, id: ShipId, mut order: Order) -> bool {
        let Some(s) = self.ships.get(&id) else {
            return false;
        };
        if s.ai.script_absolute != 0 && (order.kind != OrderKind::Hole || s.speed <= 0.0) {
            return false;
        }
        match order.kind {
            OrderKind::TakeOff => {
                // «Договор с игроком» снимает сама выдача, и в космосе.
                let grounded = s.planet.is_some() || s.docked.is_some();
                if self.day_speed(s) > 0.0
                    && let Some(s) = self.ships.get_mut(&id)
                {
                    s.ai.cargo_pact = 0;
                }
                if !grounded {
                    return false;
                }
                let others = self.takeoff_neighbours(id);
                return self.set_takeoff(id, &others).is_some();
            }
            OrderKind::Jump => {
                if let Some(p) = self.departure_point(s, order.obj) {
                    order.x = p.0;
                    order.y = p.1;
                }
                order.state = self.hyper_days(s.star, order.obj);
            }
            _ => {}
        }
        let Some(s) = self.ships.get_mut(&id) else {
            return false;
        };
        // «Состояние приказа» у полёта и пустого приказа — не рабочее поле: остаётся от прежнего приказа. Посадка выдаётся с 0, завершение посадки и стыковки ставит 1.
        // Посадка, выданная в подготовке звезды игрока, состояние не меняет. Сейвы обеих партий: новые посадки в звезде
        // игрока — 8 из 8 с прежним (после взлёта 5 с 1 и 1 с 0, из полёта 2 с 1; `r007tape_A` 344: транспорт 34 с
        // планеты 14). Приход из гипера там же — 11 из 11 с 0: приход уже обнулил состояние. В прочих звёздах новая
        // посадка — 0 у 1 533 из 1 533.
        if matches!(order.kind, OrderKind::Fly | OrderKind::None)
            || (order.kind == OrderKind::Land && self.preparing == Some(s.star))
        {
            order.state = s.order.state;
        }
        s.order = order.keeping_point(&s.order);
        if order.kind != OrderKind::None && s.planet.is_none() {
            s.docked = None;
        }
        true
    }

    fn run_star(
        &mut self,
        brain: &mut dyn Brain,
        sid: StarId,
        reissue_takeoffs: bool,
        skip: &[ShipId],
        stage: &mut dyn FnMut(&'static str),
        forecast: Vec<crate::asteroid::Orbit>,
    ) -> (Film, Vec<(ShipId, StarId)>) {
        stage("motion");
        let day = self.day;
        let steps = self.steps_of(sid);
        // Стазис: ходят только корабли игроков, прочие стоят и лишь получают урон.
        let still = self.cheat_stasis();
        let list = |w: &World| -> Vec<ShipId> {
            (w.ships.in_star(sid))
                .filter(|s| !skip.contains(&s.id))
                .map(|s| s.id)
                .collect()
        };
        let walking = |w: &World, ids: &[ShipId]| -> Vec<ShipId> {
            (ids.iter().copied())
                .filter(|id| !still || w.is_player_ship(&w.ships[id]))
                .collect()
        };
        // Негодный телепорт снят ещё в начале суток корабля, поэтому проверка стыковок его уже не видит.
        let ids = walking(self, &list(self));
        self.drop_dead_teleports(&ids);
        // Проверка стыковок — после решений и кода предметов, до плана выстрелов и путей.
        self.docking_check(sid);
        // Келлер открывает дыру и уходит в неё здесь же, и в подготовленной звезде; подкрепления ходят в эти же сутки.
        if !still && !self.bare_day(sid) {
            brain.after_decisions(self, sid);
        }
        // Дыры звезды сюжетного игрока на начало её суток — для снятия посреди суток ([`crate::ai::keller::drop_holes_mid`]).
        let holes0: BTreeMap<u32, (i32, i32)> = if self.hole_mid_star == Some(sid) {
            self.holes
                .values()
                .filter(|h| h.star1 == sid || h.star2 == sid)
                .map(|h| (h.id, (h.kind, h.day)))
                .collect()
        } else {
            BTreeMap::new()
        };
        let ids_all = list(self);
        let ids = walking(self, &ids_all);
        // «Похищен кланом» снимается в начале движения каждых суток с приказом «прыжок» в обычном космосе — до нового
        // похищения.
        for id in &ids {
            if self.ships.get(id).is_some_and(|s| {
                s.ai.kidnapped && s.order.kind == OrderKind::Jump && crate::targets::in_space(s)
            }) && let Some(s) = self.ships.get_mut(id)
            {
                s.ai.kidnapped = false;
            }
        }
        // Перегруз на шаге движения: до скоростей — перегруженный стоял бы все сутки.
        self.motion_overload(&ids);
        self.day_speeds(&ids, self.bare_day(sid));
        // Цели орудий игроков бой берёт как есть: назначения у игрока нет.
        // Взлёты NPC без «мозга» выдаются заново с текущим номером дня (игрок исполняет сохранённый приказ).
        if reissue_takeoffs {
            self.reissue_takeoffs(&ids);
        }
        if !still {
            self.base_leaves(sid);
        }
        stage("paths");
        self.dock_points(&ids);
        let mut plans = self.star_plans(sid, &ids, steps);
        // Разбитый скриптом до этих суток и не поднятый ремонтом пути не проходит.
        plans.retain(|id, _| !self.ships.get(id).is_some_and(crate::combat::broken));
        let seated = self.seated_players(sid);
        // Не хватает топлива на прыжок — приказ меняется после построения путей, путь суток остаётся.
        for id in &ids {
            if let Some(p) = plans.get(id).filter(|p| !matches!(p.end, End::Clear)) {
                self.no_fuel_jump(*id, Some((p.order.x, p.order.y)));
            }
        }
        for (id, p) in &plans {
            if let (Some(rep), Some(s)) = (p.rep, self.ships.get_mut(id)) {
                s.ai.rep = rep;
            }
        }
        // Базы `CB`, появляющиеся в своей же звезде: итог их цикла похищений пузырём.
        self.cb_cycle_results(sid, &plans);
        // Цикл похищений баз `CB` — при подготовке ухода в гипер.
        self.cb_abductions(sid, &ids, &mut plans);

        let returning = self.drones_arriving(sid, &plans);
        // Подбор предметов крюками: шаги, на которых корабль втягивает предмет и стоит.
        let mut listed: Vec<ShipId> = ids.clone();
        listed.sort_by_key(|id| (self.ships[id].list_pos, *id));
        self.motion_pickups(&listed);
        let hooks = crate::hook::HookRun::new(self, sid, &listed);
        // Бой видит все корабли звезды, и стоящие в стазисе.
        listed = ids_all.clone();
        listed.sort_by_key(|id| (self.ships[id].list_pos, *id));
        // Эффект базы у похищенных — не больше одного за сутки звезды, у первого по списку.
        let mut shown = false;
        for id in &listed {
            if let Some(p) = plans.get_mut(id).filter(|p| p.abduct_at.is_some()) {
                if shown {
                    p.abduct_at = None;
                }
                shown = true;
            }
        }
        // Путь доступен скриптам лишь пока идёт бой звезды. Без подключённой
        // библиотеки копия не нужна.
        if self.cfg_main.block("Data.ScriptLibs").is_some() {
            self.ai.script_paths = plans.iter().map(|(&id, p)| (id, p.nodes.clone())).collect();
        }
        // Перехватчики флагманов: после путей, до первого шага — бьют в те же сутки.
        // Тот же обход по списку звезды — износ форсажа каждого корабля сразу
        // после выпуска. Событие 39 уже не может поменять построенный путь суток.
        self.launch_and_wear(&walking(self, &listed));
        stage("combat");
        let (mut combat, mut hooks) =
            self.combat_with_orbits(sid, &listed, &plans, steps, hooks, forecast);
        stage("motion");
        plans.append(&mut combat.halted);
        plans.append(&mut combat.reconnected);
        for (id, nodes) in std::mem::take(&mut self.ai.script_paths) {
            if let Some(p) = plans.get_mut(&id) {
                p.nodes = nodes;
            }
        }
        self.hook_idle(&hooks, &mut plans, steps);
        for (id, at) in &hooks.idle_at {
            if let Some(p) = plans.get_mut(id) {
                p.idle_at = at.clone();
            }
        }

        // Применение.
        let mut events: Vec<Event> = returning
            .into_iter()
            .map(|ship| Event {
                frame: 0,
                kind: EventKind::DroneReturn { ship },
            })
            .collect();
        let mut tracks: Vec<ShipTrack> = Vec::new();
        let mut jumped: Vec<(ShipId, StarId)> = Vec::new();
        self.cut_dead_players(&combat.dead, &mut plans, &mut events);
        // Порядок ухода из звезды — порядок прихода в список звезды назначения:
        // телепорты, затем прыжки и входы в дыру по шагам, на одном шаге — по списку.
        let left_at: BTreeMap<ShipId, (usize, u32)> = (plans.iter())
            .filter_map(|(id, p)| Some((*id, (p.leave_step(), self.ships.get(id)?.list_pos))))
            .collect();
        // Севшие в эти сутки игроки: разбор карьеры и износ посадки — после переноса боя, ниже.
        let berthed: Vec<(ShipId, Option<PlanetId>)> = (plans.iter())
            .filter_map(|(id, p)| match p.end {
                End::Land(planet) => Some((*id, Some(planet))),
                End::Dock(_) => Some((*id, None)),
                _ => None,
            })
            .filter(|(id, _)| self.ships.get(id).is_some_and(|s| self.is_player_ship(s)))
            .collect();
        let departed: Vec<ShipId> = (plans.iter())
            .filter(|(_, p)| matches!(p.end, End::Depart { .. } | End::HoleEnter { .. }))
            .map(|(id, _)| *id)
            .collect();
        // Севший, пристыкованный и ушедший теряет список «что подобрать» целиком.
        let unlisted: Vec<ShipId> = (plans.iter())
            .filter(|(_, p)| {
                matches!(
                    p.end,
                    End::Land(_) | End::Dock(_) | End::Depart { .. } | End::HoleEnter { .. }
                )
            })
            .map(|(id, _)| *id)
            .collect();
        for (id, plan) in plans {
            self.apply_plan(id, plan, steps, &mut events, &mut tracks, &mut jumped);
        }
        jumped.sort_by_key(|(id, _)| left_at.get(id).copied().unwrap_or((usize::MAX, u32::MAX)));
        if self.hole_mid_star == Some(sid) {
            self.holes_mid_day(sid, steps, &holes0, &mut events);
        }
        // Подбор предметов крюком: кадр шага подбора, точка предмета.
        for &(ship, item) in &hooks.picked {
            if let Some(&(k, at)) = hooks.picked_at.get(&item) {
                events.push(Event {
                    frame: frame_of(k, steps),
                    kind: EventKind::ItemTaken {
                        item,
                        ship,
                        at: (at.0 as f32, at.1 as f32),
                    },
                });
            }
        }
        // Починка флагмана узлами: игрок в этой звезде в обычном космосе — число `−р` на
        // флагмане в конце плёнки, как у попадания (выстрел без картинки в себя, как у высасывания).
        let player_here = self
            .ships
            .in_star(sid)
            .any(|x| !x.hyper && self.is_player_ship(x));
        let (here, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.ai.flag_repairs)
            .into_iter()
            .partition(|(id, _)| ids_all.contains(id) || !self.ships.contains_key(id));
        self.ai.flag_repairs = rest;
        if player_here {
            for (id, r) in here
                .into_iter()
                .filter(|(id, _)| self.ships.contains_key(id))
            {
                events.push(Event {
                    frame: frame_of(steps, steps),
                    kind: EventKind::Shot {
                        from: id,
                        to: id,
                        to_kind: mv_film::TO_SHIP,
                        effect: mv_film::ShotEffect::NoGraph,
                        palette: 0,
                        damage: -r,
                        killed: false,
                        sound: false,
                    },
                });
            }
        }
        self.still_tracks(&ids_all, &mut tracks);
        events.sort_by_key(|e| e.frame);
        // Сдвиг к предмету после последнего втягивания.
        self.hook_shift(sid, &hooks.shift);
        // Трюмы уже изменены на шагах боя. Здесь остаются координаты и списки целей.
        hooks.picked.clear();
        self.apply_hooks(sid, &hooks);
        self.apply_combat(
            sid,
            &combat,
            |k| frame_of(k, steps),
            &mut events,
            &mut tracks,
        );
        // Ушедшего в гипер код мог в эти же сутки вернуть или поставить на планету — звезды он уже не меняет.
        jumped.retain(|(id, _)| self.ships.get(id).is_none_or(|s| s.hyper));
        for (id, planet) in berthed {
            if combat.dead.iter().any(|d| d.0 == id) {
                continue;
            }
            // Разбор активности карьеры игрока при посадке и стыковке: до переноса боя его
            // итог затирали бы копии начала суток.
            self.career_analysis(id);
            if let Some(p) = planet {
                self.wear_landing(id, p);
            }
        }
        // Правка списка подбора посреди боя помнит и цели, взятые на следующих шагах.
        for id in hooks.lists.keys() {
            let items = self.stars.get(&sid).map_or(&[][..], |st| &st.items);
            if let Some(s) = self.ships.get_mut(id) {
                s.ai.pickups.retain(|p| items.iter().any(|i| i.id == *p));
            }
        }
        for id in unlisted {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.pickups.clear();
            }
        }
        // Ушедший прыжком или в дыру уводит и пристыкованных к нему: за каждым — та же чистка звезды.
        for &(id, _) in &jumped {
            let whole = departed.contains(&id) && !combat.dead.iter().any(|d| d.0 == id);
            let riders = if whole {
                self.whole_riders(sid, id)
            } else {
                Vec::new()
            };
            if !riders.is_empty() {
                self.leave_star(sid, &riders);
            }
        }
        // Конец суток звезды: погибшие уходят из мира, ссылки на них снимаются.
        // Спасённые рейнджеры переходят в звёзды назначения в конце суток, как ушедшие в гипер.
        self.burn_star_items(sid);
        self.land_script_items(sid);
        // До конца суток звезды ушедший стоит в последнем узле пути: сбитый в эти сутки игрок погиб в
        // космосе, а не в гипере, — обломки и капсула там.
        for (id, _) in combat.dead.iter().filter(|d| departed.contains(&d.0)) {
            let mine = (self.ships.get(id)).is_some_and(|s| self.is_player_ship(s));
            if let Some(s) = self.ships.get_mut(id).filter(|_| mine) {
                s.hyper = false;
            }
        }
        // Гибель пристыкованных — после «начала хвоста»: звуки и эффекты её кода — на следующем кадре.
        if self.filming == Some((sid, true)) {
            self.film_step = Some((sid, mv_film::TAIL_START + 1));
        }
        let rescued = self.star_day_deaths(sid, &combat.dead, &seated);
        self.film_step = None;
        jumped.extend(rescued);
        // Перехватчики на корабле не в обычном космосе (сел, пристыковался, ушёл в гипер) снимаются в конце суток.
        for id in self.ships.ids_in(sid).iter() {
            let hidden = |s: &Ship| s.ai.swarm != (0, 0) && !crate::targets::in_space(s);
            if self.ships.get(id).is_some_and(hidden)
                && let Some(s) = self.ships.get_mut(id)
            {
                crate::flagship::set_swarm(s, 0, 0);
            }
        }
        self.clean_targets(sid);
        for (look, gear) in std::mem::take(&mut combat.thrown) {
            let stays =
                (self.stars.get(&sid)).is_some_and(|st| st.items.iter().any(|i| i.id == look.id));
            if steps == STEPS_PLAYER_STAR && !stays {
                self.film_items.push((sid, look, gear));
            }
        }

        // Пути астероидов за день — из боя.
        let asteroids = std::mem::take(&mut combat.rock_tracks);
        // Пути ракет и торпед за день.
        let missiles = std::mem::take(&mut combat.missile_tracks);
        // Втягиваемые крюком предметы: путь по шагам.
        let items = hooks
            .pulls
            .iter()
            .map(|(&id, keys)| AsteroidTrack {
                id,
                keys: keys
                    .iter()
                    .map(|&(k, (x, y))| PointKey {
                        frame: frame_of(k, steps),
                        x: x as f32,
                        y: y as f32,
                    })
                    .collect(),
            })
            .collect();
        // Пристыкованный за эти сутки остаётся в последнем узле пути стыковки; место хозяина он получает в свои
        // следующие сутки — началом плана.
        let planets = self.planet_tracks(sid);
        let (taken, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.script_takes)
            .into_iter()
            .partition(|(z, _)| *z == sid);
        self.script_takes = rest;
        events.extend(taken.into_iter().map(|(_, ev)| ev));
        for (&(z, id), &from) in &self.connections {
            if z != sid {
                continue;
            }
            if let Some(s) = self
                .ships
                .get_mut(&id)
                .filter(|s| crate::targets::in_space(s))
            {
                s.look.alpha = 255;
            }
            if let Some(track) = tracks.iter_mut().find(|t| t.id == id) {
                track.from = from.min(track.to);
                // Сжатие пути могло убрать неподвижные ключи префикса.
                if let Some(mut first) = track.keys.first().cloned() {
                    first.frame = track.from;
                    track.keys.retain(|k| k.frame > track.from);
                    track.keys.insert(0, first);
                }
            }
        }
        let (fx, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.film_fx)
            .into_iter()
            .partition(|(s, _)| *s == sid);
        self.film_fx = rest;
        (
            Film {
                star: sid,
                day,
                planets,
                ships: tracks,
                events,
                asteroids,
                missiles,
                items,
                fx: fx.into_iter().map(|f| f.1).collect(),
                swarm: std::mem::take(&mut combat.swarm),
                camera: combat.camera,
            },
            jumped,
        )
    }

    /// Игрок, сбитый раньше конца своего пути, остаётся в последнем пройденном узле: посадки, стыковки и ухода не было —
    /// ни топлива на прыжок, ни скриптов посадки, — и погиб он в космосе, с обломками и капсулой там. У прочих кораблей путь прежний: спасённый рейнджер живёт дальше.
    pub(crate) fn cut_dead_players(
        &self,
        dead: &[(ShipId, usize)],
        plans: &mut BTreeMap<ShipId, Plan>,
        events: &mut Vec<Event>,
    ) {
        for &(id, k) in dead {
            let Some(s) = self.ships.get(&id).filter(|s| self.is_player_ship(s)) else {
                continue;
            };
            // Шаги втягивания узлов не дают.
            let walked = |p: &Plan| k - p.idle_at.iter().filter(|&&i| i < k).count();
            let Some(p) = plans.get_mut(&id).filter(|p| walked(p) < p.stop) else {
                continue;
            };
            match p.end {
                // Взлёт сразу в гипер: корабль ещё у причала.
                End::Depart { .. } if s.planet.is_some() || s.docked.is_some() => continue,
                End::Arrived
                | End::Land(_)
                | End::Dock(_)
                | End::Depart { .. }
                | End::HoleEnter { .. } => {
                    // Ворота гипера открылись на кадре 1 — до гибели.
                    if let End::Depart { to, .. } = p.end {
                        events.push(Event {
                            frame: 1,
                            kind: EventKind::HyperOut {
                                ship: id,
                                to_star: to,
                                gate: gate_out(p),
                                abducted: s.ai.kidnapped,
                                named: self.gate_named(id, s.star, to) && !s.ai.kidnapped,
                                queued: false,
                            },
                        });
                    }
                    (p.end, p.order, p.absolute) = (End::Move, s.order, None);
                }
                // Телепорт — не путь по узлам.
                End::TeleportOut { .. } | End::TeleportIn | End::TeleportHere { .. } => continue,
                _ => {}
            }
            p.stop = walked(p);
        }
    }

    /// Корабли в космосе без плана движения (станции и прочие стоящие) — дорожка из одной точки на весь день, чтобы
    /// клиент знал их место (как `still_film` сервера).
    fn still_tracks(&self, ids: &[ShipId], tracks: &mut Vec<ShipTrack>) {
        for id in ids {
            let Some(s) = self.ships.get(id).filter(|s| crate::targets::in_space(s)) else {
                continue;
            };
            if tracks.iter().any(|t| t.id == *id) {
                continue;
            }
            tracks.push(ShipTrack {
                id: *id,
                keys: vec![Key {
                    frame: 0,
                    x: s.x as f32,
                    y: s.y as f32,
                    angle: s.angle as f32,
                }],
                from: 0,
                to: FRAMES - 1,
            });
        }
    }

    /// Скорости дня по снаряжению, форсаж NPC и суточная прибавка выхода двигателя. В урезанные сутки звезды `bare`
    /// ([`Self::bare_day`]) — только скорости.
    fn day_speeds(&mut self, ids: &[ShipId], bare: bool) {
        // Скорости дня по снаряжению. Форсаж NPC: если включение сегодня вызывалось, скорость
        // считается с его итогом; если нет — с признаком из начала суток, а сам признак у корабля в космосе после
        // этого снят (в игре он снимается в общей части суток без пересчёта скорости).
        let speeds = crate::parallel::ordered(ids, 32, |id| self.day_speed(&self.ships[id]));
        for (id, v) in ids.iter().zip(speeds) {
            if let Some(s) = self.ships.get_mut(id) {
                s.speed = v;
                if bare {
                    continue;
                }
                let npc = !s.human && s.player.is_none();
                let in_space = s.planet.is_none() && s.docked.is_none() && !s.hyper;
                if npc && in_space && !s.ai.speed_recalc {
                    s.afterburner = false;
                }
                // Перемирие на планете и в гипере снимается у любого корабля. `r007tape_A` 344: пират 847 на планете 151 — перемирие с рейнджером 36 снято.
                if s.planet.is_some() || s.hyper {
                    s.ai.clear_truces();
                }
                s.ai.speed_recalc = false;
            }
            // Суточная прибавка выхода двигателя: +10, не выше 100, у каждого корабля списка звезды
            // — в космосе, на планете, у станции и в гипере. Скорость дня уже посчитана. У игроков партии — в их сутках
            // ([`Self::player_day`]), до движения.
            if !self.has_player_day(*id) {
                self.engine_recovers(*id);
            }
            self.artefacts_day(*id);
            // Общая часть суток у игрока и станции — здесь; у NPC знание техники растёт до решений (`ai::opening`).
            if self
                .ships
                .get(id)
                .is_some_and(|s| s.human || s.player.is_some() || s.is_station())
            {
                self.visit_tech(*id);
            }
        }
    }

    /// Взлёты NPC заново, с конфликтом курсов.
    fn reissue_takeoffs(&mut self, ids: &[ShipId]) {
        for id in ids {
            let s = &self.ships[id];
            if s.order.kind != OrderKind::TakeOff
                || (s.planet.is_none() && s.docked.is_none())
                || s.human
                || s.player.is_some()
            {
                continue;
            }
            // Конфликт курсов — со всеми, у кого приказ взлёта с того же места (и с ещё не пересчитанными).
            let others = self.takeoff_neighbours(*id);
            self.set_takeoff(*id, &others);
        }
    }

    /// Планы дня кораблей звезды; ведомые — после остальных, по порядку списка.
    /// Корабль начинает путь сейчас. Узлы до k — только смещение
    /// по времени для расчёта попаданий и момента посадки.
    pub(crate) fn connect_plan(&self, z: StarId, id: ShipId, k: usize, steps: usize) -> Plan {
        let s = &self.ships[&id];
        let mut plan = self
            .star_plans(z, &[id], steps)
            .remove(&id)
            .unwrap_or_else(|| Plan::new(s));
        if plan.stop + k > steps
            && matches!(
                plan.end,
                End::Arrived | End::Land(_) | End::Dock(_) | End::HoleEnter { .. }
            )
        {
            plan.end = End::Move;
            plan.order = s.order;
            plan.absolute = None;
        }
        if let End::TeleportHere { ref mut half } = plan.end {
            *half = (*half + k).min(steps);
        }
        plan.stop = (plan.stop + k).min(steps);
        plan.nodes.splice(0..0, std::iter::repeat_n(plan.start, k));
        plan
    }

    /// Телепорт без двигателя или бака снимается до путей и боя: корабль стоит, стреляет и получает
    /// урон, а ведомые и садящиеся на него приказа не теряют.
    fn drop_dead_teleports(&mut self, ids: &[ShipId]) {
        for id in ids {
            if let Some(s) = self.ships.get_mut(id)
                && crate::plan::teleport_refused(s)
            {
                s.order.clear();
                s.ai.absolute = false;
            }
        }
    }

    /// Уход базы телепортом в другую звезду — до первого шага суток.
    /// Для неё и для каждого пристыкованного к ней, дальше по цепочке стыковок, — [`World::leave_star`].
    pub(crate) fn base_leaves(&mut self, sid: StarId) {
        let hosts: Vec<ShipId> = (self.ships.in_star(sid))
            .filter(|s| {
                s.order.kind == OrderKind::Teleport
                    && s.order.obj != sid
                    && crate::targets::in_space(s)
            })
            .map(|s| s.id)
            .collect();
        if hosts.is_empty() {
            return;
        }
        let riders: Vec<ShipId> = (hosts.iter())
            .flat_map(|&h| self.whole_riders(sid, h))
            .collect();
        self.leave_star(sid, &[hosts, riders].concat());
    }

    /// Не разбитые корабли, которые уходят из звезды вместе с `host` ([`World::riders`]).
    pub(crate) fn whole_riders(&self, sid: StarId, host: ShipId) -> Vec<ShipId> {
        let mut out = self.riders(sid, host);
        out.retain(|id| !self.ships.get(id).is_some_and(crate::combat::broken));
        out
    }

    /// Корабли `gone` уходят из звезды `sid`: у кораблей звезды снимаются следование за ними,
    /// посадка на них и цели орудий на них, у их дронов — «следовать за хозяином», у них самих — цели орудий и список
    /// подбора. Собственный приказ ушедшего не меняется. Следование и посадка корабля под замком скрипта остаются.
    pub(crate) fn leave_star(&mut self, sid: StarId, gone: &[ShipId]) {
        let ids: Vec<ShipId> = self.ships.in_star(sid).map(|s| s.id).collect();
        for id in ids {
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            let left = gone.contains(&id);
            let to_gone = match s.order.kind {
                OrderKind::Follow => gone.contains(&s.order.obj),
                OrderKind::Land => {
                    s.order.obj & OBJ_SHIP_BIT != 0 && gone.contains(&(s.order.obj & !OBJ_SHIP_BIT))
                }
                _ => false,
            };
            // Под замком скрипта следование и посадка остаются.
            if to_gone && s.ai.script_absolute == 0 {
                s.order.clear();
                s.ai.absolute = false;
            }
            for it in &mut s.gear.equipment {
                if left
                    || (it.target.0 == crate::targets::TARGET_SHIP && gone.contains(&it.target.1))
                {
                    it.target = (0, 0);
                }
            }
            if let Some(d) = s.ai.drone.as_mut()
                && gone.contains(&d.master)
            {
                d.follow = false;
            }
            if left {
                s.ai.pickups.clear();
            }
        }
    }

    pub(crate) fn star_plans(
        &self,
        sid: StarId,
        ids: &[ShipId],
        steps: usize,
    ) -> BTreeMap<ShipId, Plan> {
        let day = self.day;
        let star = &self.stars[&sid];
        let ctx = Ctx {
            star,
            steps,
            day,
            has_player: steps == STEPS_PLAYER_STAR,
        };
        let mut plans: BTreeMap<ShipId, Plan> = BTreeMap::new();
        let mut followers: Vec<ShipId> = Vec::new();
        // Следование читает уже готовые пути целей. Остальные корабли
        // читают один и тот же снимок звезды и не трогают генераторы мира.
        let paths = crate::parallel::ordered(ids, 20, |id| {
            let s = &self.ships[id];
            if !s.hyper
                && s.planet.is_none()
                && s.docked.is_none()
                && s.order.kind == OrderKind::Follow
            {
                None
            } else {
                Some(self.plan_ship(*id, &ctx))
            }
        });
        for (&id, plan) in ids.iter().zip(paths) {
            match plan {
                None => followers.push(id),
                Some(Some(p)) => {
                    plans.insert(id, p);
                }
                Some(None) => {}
            }
        }
        followers.sort_by_key(|id| (self.ships[id].list_pos, *id));
        for (id, p) in self.plan_followers(&followers, &ctx, &mut plans) {
            plans.insert(id, p);
        }
        // Звезда игрока: уход группой и растаскивание путей.
        self.group_departures(&ctx, &mut plans);
        self.untangle(&ctx, &mut plans);
        self.pickup_holds_departures(sid, steps, &mut plans);
        self.fuel_holds_departures(&ctx, &mut plans);
        self.followers_left(&followers, &ctx, &mut plans);
        plans
    }

    /// Подбор отменяет построенный уход в гипер, посадку и
    /// стыковку: предмет списка подбора в радиусе крюка от любого узла пути,
    /// кроме последнего, — корабль проходит путь до конца и остаётся в космосе с прежним приказом. У прыжка точка приказа —
    /// последний узел; назавтра уход решается заново. Вход в дыру не отменяется.
    pub(crate) fn pickup_holds_departures(
        &self,
        star: StarId,
        steps: usize,
        plans: &mut BTreeMap<ShipId, Plan>,
    ) {
        let Some(st) = self.stars.get(&star) else {
            return;
        };
        for (id, p) in plans.iter_mut() {
            if !matches!(p.end, End::Depart { .. } | End::Land(_) | End::Dock(_)) {
                continue;
            }
            let Some(s) = (self.ships.get(id))
                .filter(|s| !s.ai.pickups.is_empty() && crate::targets::in_space(s))
            else {
                continue;
            };
            let Some((radius, _, _)) = self.hook_params(s) else {
                continue;
            };
            let Some((last, rest)) = p.nodes.split_last() else {
                continue;
            };
            let near = (st.items.iter())
                .filter(|i| s.ai.pickups.contains(&i.id))
                .any(|i| {
                    rest.iter()
                        .any(|n| crate::path::dist(n.pt(), (i.x, i.y)) <= radius)
                });
            if near {
                let at = last.pt();
                p.order = s.order;
                if matches!(p.end, End::Depart { .. }) {
                    (p.order.x, p.order.y) = at;
                }
                p.stop = p.nodes.len().min(steps);
                p.end = End::Move;
            }
        }
    }

    /// Простой на втягивании укорачивает путь; посадка, стыковка и прилёт отменяются.
    pub(crate) fn hook_idle(
        &self,
        hooks: &crate::hook::HookDay,
        plans: &mut BTreeMap<ShipId, Plan>,
        steps: usize,
    ) {
        // Сам подбор отменяет посадку и стыковку, даже когда простоя не было.
        for (id, _) in &hooks.picked {
            // Код мода мог убрать корабль посреди боя.
            if let (Some(p), Some(s)) = (plans.get_mut(id), self.ships.get(id))
                && matches!(p.end, End::Land(_) | End::Dock(_))
            {
                p.stop = steps.min(p.nodes.len());
                p.end = End::Move;
                p.order = s.order;
            }
        }
        // Втягивание задерживает вход в дыру, а не дошедший за сутки не входит вовсе: ведомые теряют следование на шаге
        // настоящего входа, без входа — не теряют.
        let late: BTreeMap<ShipId, (usize, bool)> = (hooks.idle.iter())
            .filter_map(|(id, &idle)| {
                let p = plans.get(id)?;
                (idle > 0 && matches!(p.end, End::HoleEnter { .. }))
                    .then(|| (*id, (idle, p.nodes.len() + idle <= steps)))
            })
            .collect();
        if !late.is_empty() {
            for p in plans.values_mut() {
                let Some((stop, order)) = p.before_left else {
                    continue;
                };
                match late.get(&order.obj) {
                    Some(&(idle, true)) => p.stop = stop.min(p.stop + idle),
                    Some(&(_, false)) => {
                        (p.stop, p.order, p.end) = (stop, order, End::Move);
                        p.before_left = None;
                    }
                    None => {}
                }
            }
        }
        for (id, idle) in &hooks.idle {
            let (Some(p), Some(s)) = (plans.get_mut(id), self.ships.get(id)) else {
                continue;
            };
            let limit = steps.saturating_sub(*idle);
            // Втягивание отменяет посадку и стыковку и при коротком пути: корабль идёт до хвоста, приказ остаётся. Длинный путь — ниже (стоп на `шаги − простой`).
            if *idle > 0 && matches!(p.end, End::Land(_) | End::Dock(_)) && p.nodes.len() <= limit {
                p.stop = p.nodes.len();
                p.end = End::Move;
                p.order = s.order;
                continue;
            }
            if *idle > 0 && p.nodes.len() > limit && !matches!(p.end, End::Depart { .. }) {
                p.stop = limit.min(p.nodes.len());
                if matches!(
                    p.end,
                    End::Land(_) | End::Dock(_) | End::Arrived | End::HoleEnter { .. }
                ) {
                    // Посадка, прилёт и вход в дыру в эти сутки не случаются: корабль идёт до конца пути, приказ
                    // остаётся. В дыру входят, только дойдя до точки приказа.
                    p.end = End::Move;
                    p.order = s.order;
                    p.absolute = None;
                }
            }
        }
    }

    /// Сдвиг к предмету после последнего втягивания.
    fn hook_shift(&mut self, sid: StarId, shift: &BTreeMap<ShipId, (f64, f64)>) {
        for (id, sh) in shift {
            if let Some(s) = self.ships.get_mut(id)
                && s.star == sid
                && s.planet.is_none()
                && s.docked.is_none()
                && !s.hyper
            {
                s.x += sh.0;
                s.y += sh.1;
            }
        }
    }

    /// Дорожки планет звезды для плёнки.
    fn planet_tracks(&self, sid: StarId) -> Vec<PlanetTrack> {
        self.stars[&sid]
            .planets
            .iter()
            .filter_map(|p| self.planets.get(p))
            .map(|p| PlanetTrack {
                id: p.id,
                r: p.orbit_r as f32,
                angle0: p.orbit_angle as f32,
                speed: p.orbit_speed as f32,
            })
            .collect()
    }

    /// Применить план корабля: положение, исход (посадка, прыжок, приход …), события и дорожка плёнки.
    pub(crate) fn apply_plan(
        &mut self,
        id: ShipId,
        plan: Plan,
        steps: usize,
        events: &mut Vec<Event>,
        tracks: &mut Vec<ShipTrack>,
        jumped: &mut Vec<(ShipId, StarId)>,
    ) {
        let fin = plan.finish();
        let last = FRAMES - 1;
        let stop_frame = frame_of(plan.stop, steps);
        let (mut visible, mut to) = (true, last);
        // Код шага мог убрать корабль после построения плана (ShuMercsHQ).
        let Some(ship) = self.ships.get(&id) else {
            return;
        };
        let star = ship.star;
        let from = self.connections.get(&(star, id)).copied().unwrap_or(0);
        let shifted = |n| (from + frame_of(n, steps)).min(last);
        let player = self.is_player_ship(ship);
        // Подпись ворот: звезда назначения при уходе, откуда пришёл — при приходе.
        let named = match plan.end {
            End::Depart { to: dest, .. } => self.gate_named(id, star, dest),
            End::JumpArrive => self.gate_named(id, star, self.ships[&id].from_star),
            _ => false,
        };
        let terron = self.terron_id();
        let mut docked_terron = None;
        // Посадка и прыжок — глобальные скрипты в конце суток.
        match plan.end {
            End::Land(_) if player && ship.player.is_some() => {
                self.ai.global_runs.push((id, star, 0))
            }
            End::Depart { .. } | End::HoleEnter { .. } if player => {
                self.ai.global_runs.push((id, star, 2));
            }
            // Вход 3 — перед последними сутками гипера, а не при прибытии ([`World::player_travel_runs`]); из дыры его
            // запускает итог боя.
            _ => {}
        }
        // Приход игрока из гипера или дыры: отчёт о простаивающих зондах этой звезды.
        if player && matches!(plan.end, End::JumpArrive | End::HoleExit) {
            self.idle_probes_message(id);
        }
        // Прибытие игрока гиперпрыжком — `JUMPER` +1.
        if matches!(plan.end, End::JumpArrive) {
            self.ach_add(id, "JUMPER", 1);
        }
        let Some(s) = self.ships.get_mut(&id) else {
            return;
        };
        let old_order = s.order;
        s.x = fin.x;
        s.y = fin.y;
        s.angle = fin.h;
        s.order = plan.order;
        if let Some(a) = plan.absolute {
            s.ai.absolute = a;
        }
        if plan.burn_off {
            s.afterburner = false;
        }
        let was_planet = s.planet;
        let was_docked = s.docked;
        let mut entered = None;
        // Обычный прыжок игрока при «старом гипере»: звёзды отправления и назначения.
        let mut old_hyper = None;
        match plan.end {
            End::Move | End::Arrived => {}
            // «Снять приказ» сбрасывает и признак «абсолютный».
            End::Clear => s.ai.absolute = false,
            End::Land(p) => {
                s.planet = Some(p);
                // Посадка на планету (не стыковка) снимает «похищен кланом».
                s.ai.kidnapped = false;
                // «Последнюю планету посадки» посадка не пишет — её пишет взлёт ([`World::set_takeoff`]).
                // Исполненный приказ снимается вместе с признаком «абсолютный», как у телепорта.
                s.ai.absolute = false;
                s.afterburner = false;
                // Посадка на планету возвращает выход двигателей к 100.
                for e in s
                    .gear
                    .equipment
                    .iter_mut()
                    .filter(|i| i.kind == crate::speed::ENGINE)
                {
                    e.out = 100;
                }
                to = frame_of(plan.stop.max(1), steps);
                events.push(Event {
                    frame: to,
                    kind: EventKind::Land {
                        ship: id,
                        planet: p,
                    },
                });
            }
            End::Dock(t) => {
                s.docked = Some(t);
                s.afterburner = false;
                // Стыковка, как и посадка, возвращает выход двигателей к 100.
                for e in (s.gear.equipment.iter_mut()).filter(|i| i.kind == crate::speed::ENGINE) {
                    e.out = 100;
                }
                // Исполненная стыковка снимает и признак «абсолютный», как посадка.
                s.ai.absolute = false;
                let at =
                    (plan.idle_at.iter()).fold(plan.stop.max(1), |n, &i| n + usize::from(i < n));
                to = frame_of(at.min(steps), steps);
                events.push(Event {
                    frame: to,
                    kind: EventKind::Dock {
                        ship: id,
                        station: t,
                    },
                });
                if player && terron == Some(t) {
                    docked_terron = Some(t);
                }
            }
            End::Depart { to: dest, days } => {
                // Перелёт «по очереди»: взлёт сразу в гипер — посадка и стыковка снимаются, ворота «с
                // эффектом похитителя», топливо не тратится.
                let shuffle = player && s.ai.route_star == dest;
                if shuffle {
                    if let Some(p) = was_planet {
                        events.push(Event {
                            frame: from,
                            kind: EventKind::TakeOff {
                                ship: id,
                                planet: p,
                            },
                        });
                    }
                    s.ai.cargo_pact = 0;
                    s.planet = None;
                    s.docked = None;
                }
                // Звезду-источник пишет перенос.
                s.hyper = true;
                s.order.state = days;
                s.afterburner = false;
                to = stop_frame;
                // Начало ухода — кадр 1 с воротами; исчезновение — кадр конца пути ухода.
                events.push(Event {
                    frame: 1,
                    kind: EventKind::HyperOut {
                        ship: id,
                        to_star: dest,
                        gate: gate_out(&plan),
                        abducted: s.ai.kidnapped || shuffle,
                        named: named && !s.ai.kidnapped && !shuffle,
                        queued: shuffle,
                    },
                });
                events.push(Event {
                    frame: to,
                    kind: EventKind::JumpOut {
                        ship: id,
                        to_star: dest,
                    },
                });
                jumped.push((id, dest));
                if player && !shuffle {
                    old_hyper = Some((star, dest));
                }
                // Режим партии «патроны» — игроку топливо не списывается.
                let cost = if shuffle || self.cheat_ammo(id) {
                    0
                } else {
                    self.star_dist(star, dest).unwrap_or(0.0).round_ties_even() as u32
                };
                if let Some(t) = self.ships.get_mut(&id).and_then(|s| {
                    s.gear
                        .equipment
                        .iter_mut()
                        .find(|i| i.kind == 43 && i.installed)
                }) {
                    t.fuel = t.fuel.saturating_sub(cost);
                }
            }
            End::HoleEnter { hole, side } => {
                let dest = self.holes.get(&hole).map_or(star, |h| h.star(1 - side));
                s.hyper = true;
                // Вход в дыру снимает «похищен кланом».
                s.ai.kidnapped = false;
                // Звезду-источник пишет перенос, и только в другую звезду: у Келлера, ушедшего в дыру миссии, она прежняя
                // (`r007tape_A` 360…366: 66 — звезда до переноса к цели).
                s.order.state = 2 | (side << 16);
                s.afterburner = false;
                to = stop_frame;
                events.push(Event {
                    frame: to,
                    kind: EventKind::JumpOut {
                        ship: id,
                        to_star: dest,
                    },
                });
                events.push(Event {
                    frame: to,
                    kind: EventKind::HoleIn { ship: id, hole },
                });
                jumped.push((id, dest));
                entered = Some(hole);
            }
            End::HoleExit | End::JumpArrive => {
                s.hyper = false;
                // Приход: приказ снимается вместе с «абсолютным».
                s.ai.absolute = false;
                // Приход игрока в звезду — раскрытие серий маскировки сброшено.
                if player {
                    s.ai.chameleon_revealed = [false; 3];
                }
                // Эффект похитителя у ворот прихода: похищен или игрок перелёта по очереди.
                let effect = s.ai.kidnapped || (player && s.ai.route_star == star);
                // Приход перелёта «по очереди»: выход двигателя := 0 %, звезда перелёта снимается; у
                // похищенного базой `CB` — тоже 0 %.
                let queued = player && s.ai.route_star == star;
                if (queued || s.ai.kidnapped) && matches!(plan.end, End::JumpArrive) {
                    if queued {
                        s.ai.route_star = 0;
                    }
                    for e in s
                        .gear
                        .equipment
                        .iter_mut()
                        .filter(|i| i.kind == crate::speed::ENGINE)
                    {
                        e.out = 0;
                    }
                }
                events.push(Event {
                    frame: from,
                    kind: EventKind::JumpIn {
                        ship: id,
                        from_star: s.from_star,
                    },
                });
                // Из гипера — ворота на кадре 1; из дыры — свой признак, звука гипера нет.
                events.push(if matches!(plan.end, End::JumpArrive) {
                    Event {
                        frame: 1,
                        kind: EventKind::HyperIn {
                            ship: id,
                            from_star: s.from_star,
                            gate: gate_in(&plan),
                            effect,
                            named: named && !s.ai.kidnapped,
                            abduct: plan.abduct_at.map(|(x, y)| (x as f32, y as f32)),
                        },
                    }
                } else {
                    Event {
                        frame: from,
                        kind: EventKind::HoleOut {
                            ship: id,
                            hole: old_order.obj,
                        },
                    }
                });
            }
            End::HyperWait => visible = false,
            End::TeleportOut { to: dest } => {
                s.hyper = true;
                s.afterburner = false;
                if dest != star {
                    s.ai.kidnapped = false;
                    jumped.push((id, dest));
                } else {
                    s.from_star = star;
                }
                to = shifted(TELEPORT_FADE_STEPS.min(steps));
                events.push(Event {
                    frame: shifted(1),
                    kind: EventKind::TeleportOut {
                        ship: id,
                        at: (s.x as f32, s.y as f32),
                        short: false,
                    },
                });
            }
            End::TeleportIn => {
                s.hyper = false;
                s.ai.absolute = false;
                s.ai.teleport_day = self.day;
                events.push(Event {
                    frame: shifted(1),
                    kind: EventKind::TeleportIn {
                        ship: id,
                        at: (s.x as f32, s.y as f32),
                        short: false,
                    },
                });
            }
            End::TeleportHere { half } => {
                s.afterburner = false;
                s.ai.absolute = false;
                events.push(Event {
                    frame: shifted(1),
                    kind: EventKind::TeleportOut {
                        ship: id,
                        at: (plan.start.x as f32, plan.start.y as f32),
                        short: true,
                    },
                });
                events.push(Event {
                    frame: frame_of((half + 1).min(steps), steps),
                    kind: EventKind::TeleportIn {
                        ship: id,
                        at: (fin.x as f32, fin.y as f32),
                        short: true,
                    },
                });
            }
            End::TakeOff => {
                if let Some(p) = was_planet {
                    events.push(Event {
                        frame: from,
                        kind: EventKind::TakeOff {
                            ship: id,
                            planet: p,
                        },
                    });
                } else if let Some(t) = was_docked {
                    // Вылет со станции проявляет корабль так же, как взлёт с планеты.
                    events.push(Event {
                        frame: from,
                        kind: EventKind::Undock {
                            ship: id,
                            station: t,
                        },
                    });
                }
                s.ai.cargo_pact = 0;
                s.planet = None;
                s.docked = None;
                s.afterburner = false;
                if player {
                    if crate::health::full(s, 3) {
                        self.dom_look.insert(id);
                    } else {
                        self.dom_look.remove(&id);
                    }
                }
            }
        }
        if matches!(plan.end, End::Land(_) | End::Dock(_)) {
            self.visit_tech(id);
        }
        if steps == STEPS_PLAYER_STAR {
            let moved = plan.stop.min(plan.nodes.len()) as f64;
            let alpha = match plan.end {
                End::Land(_) | End::Dock(_) | End::Depart { .. } | End::HoleEnter { .. } => {
                    Some(0.0)
                }
                End::TakeOff => Some(TAKEOFF_ALPHA_STEP * moved),
                End::JumpArrive => Some(if moved > 0.0 { 255.0 } else { -255.0 }),
                End::HoleExit => Some(HOLE_EXIT_ALPHA_STEP * moved),
                _ => None,
            };
            if let (Some(a), Some(s)) = (alpha, self.ships.get_mut(&id)) {
                s.look.alpha = a.round_ties_even().clamp(0.0, 255.0) as u8;
            }
        }
        if let Some(h) = entered {
            self.hole_entered(h, id);
        }
        if let Some((from, to)) = old_hyper {
            self.arcade_old_hyper(id, from, to);
        }
        // Разбор карьеры и износ посадки — после переноса боя ([`Self::run_star`]).
        if player && matches!(plan.end, End::Land(_) | End::Dock(_)) {
            self.bridge_landed(id);
            self.storage_at_landing(id);
        }
        // Первая посадка игрока на планету.
        if player && matches!(plan.end, End::Land(_) | End::Dock(_) | End::TakeOff) {
            self.note_prison_landing(id);
        }
        if player && let End::Land(p) = plan.end {
            self.first_landing(id, p);
        }
        // Игрок пристыковался к Террону — планетарный бой.
        if let Some(t) = docked_terron {
            self.robot_terron(id, t);
        }
        if visible {
            let n = plan.stop.min(plan.nodes.len());
            tracks.push(ShipTrack {
                id,
                keys: track_keys(plan.start, &plan.nodes[..n], steps, &plan.idle_at),
                from: 0,
                to,
            });
        }
    }
}
