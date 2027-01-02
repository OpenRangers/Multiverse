use super::rng::ShipRng;
use super::view::*;
use crate::econ::{rd, remap};
use crate::model::*;

/// Серия Келлера.
const KELLER: u8 = 1;
/// Пузырь анализатора об атаке Келлера.
pub(super) const ANALYZER_KEY: &str = "Artefacts.ArtAnalyzer.KellerHole";
/// Вид дыры миссии.
pub const MISSION_HOLE: i32 = 4;
/// Оценка звезды с домашней планетой игрока в начале игры: `2³¹ − 2`.
const HOME_SCORE: i64 = (1 << 31) - 2;

/// Номер живого Келлера (второй из трёх боссов).
pub fn keller_id(w: &World) -> Option<ShipId> {
    let id = w.ai.bosses[1];
    (id != 0 && w.ships.contains_key(&id)).then_some(id)
}

impl World {
    /// Разговор Келлера в бою: камера дошла до распавшегося Келлера — разговор его скрипта
    /// (диалог по полю состояния его скриптового корабля, как щелчок игрока) у игрока `player`; признак «добить»
    /// сбрасывается. `false` — Келлера или корабля игрока нет. В партии разговор
    /// получает владелец боя, кто бы он ни был: до конца разговора он — игрок скриптов.
    pub fn keller_arcade_talk(&mut self, player: PlayerId) -> bool {
        self.ai.keller_kill = false;
        let (Some(k), Some(me)) = (keller_id(self), self.players.get(&player).map(|p| p.ship))
        else {
            return false;
        };
        self.script_speaker = Some(me);
        let Some(t) = self.talk_opened(me, k) else {
            self.script_speaker = None;
            return false;
        };
        self.set_ship_talk(player, t);
        true
    }

    /// У игрока открыт разговор Келлера, которого ждёт бой аркады: сутки остальных его не закрывают.
    pub fn keller_talking(&self, player: PlayerId) -> bool {
        (self.players.get(&player))
            .is_some_and(|p| p.ship_talk.is_some() && self.script_speaker == Some(p.ship))
    }

    /// Итог разговора Келлера для боя: «добить» (`KellerKill`) и «уходит» (день ухода ≠ 0, `KellerLeave`).
    pub fn keller_arcade_answer(&mut self) -> (bool, bool) {
        self.script_speaker = None;
        (std::mem::take(&mut self.ai.keller_kill), turn(self, 4) != 0)
    }
}

/// Поле 54 корня сейва, число `n` (с нуля): 4 — день ухода Келлера, 5 — звезда исследования.
fn turn(w: &World, n: usize) -> i64 {
    w.ai.boss_turns.get(n).copied().unwrap_or(0)
}

/// Эффективная сложность `L` — сумма восьми уровней.
fn levels(w: &World) -> f64 {
    f64::from(w.effective_level())
}

/// Звёзд всего и доминаторов без своей фракции; `K` — доля звёзд доминаторов, %, с `Round`.
fn dominator_stars(w: &World) -> (usize, usize, f64) {
    let dom = w
        .stars
        .values()
        .filter(|s| !s.ai.faction && s.ai.control[0] == SIDE_DOMINATORS)
        .count();
    let all = w.stars.len();
    (
        all,
        dom,
        f64::from(rd(dom as f64 * 100.0 / all.max(1) as f64)),
    )
}

/// Доля серии `Д`: непобеждённых серий ·
/// звёзд серии / звёзд доминаторов.
pub(super) fn series_share(w: &World, series: u8) -> f64 {
    let (_, dom, _) = dominator_stars(w);
    let own = w
        .stars
        .values()
        .filter(|s| {
            !s.ai.faction && s.ai.control[0] == SIDE_DOMINATORS && s.ai.control[2] == series
        })
        .count();
    let alive = (0..3)
        .filter(|&i| w.ai.bosses[i] != 0 && w.ships.contains_key(&w.ai.bosses[i]))
        .count();
    (alive * own) as f64 / dom.max(1) as f64
}

/// Решение Келлера «0 → 1»: атака, затем подкрепление. Возвращает звезду цели, если миссия запущена.
/// Тяги — из ГПСЧ Келлера `rng`: `I[60, 80]`, `[I[5, 10]]`, при запуске — `F[1, 3]` на каждого кандидата, иначе
/// `I[0, 1000]` и, с дня 1000, до двух `I`.
pub fn decide(v: &View, rng: &mut ShipRng) -> Option<StarId> {
    launch(v, rng).map(|(star, _)| star)
}

/// То же с путём запуска: `true` — атака или поход к звезде исследования (о них говорит анализатор), `false` —
/// подкрепление.
pub(super) fn launch(v: &View, rng: &mut ShipRng) -> Option<(StarId, bool)> {
    let w = v.w;
    let cfg = &w.rules.balance.keller;
    let n = i64::from(v.day());
    let (leave, research) = (turn(w, 4), turn(w, 5));
    if w.ai.keller_state == 0 && leave == 0 {
        let a = i64::from(rng.int(cfg.attack_min, cfg.attack_max));
        let t20 = i64::from(rd(remap(
            f64::from(v.tech),
            cfg.tech_low,
            cfg.tech_high,
            cfg.extra_days,
            0.0,
        )));
        let fire = n % (a + t20).max(1) == 0
            || n % cfg.cycle == 0
            || {
                let b = i64::from(rng.int(cfg.urgent_min, cfg.urgent_max));
                n % b == 0 && dominator_stars(w).1 < cfg.last_stars
            }
            || research != 0;
        if fire {
            let target = if research != 0 {
                Some(research as StarId)
            } else {
                attack_target(v, rng)
            };
            if let Some(t) = target {
                return Some((t, true));
            }
        }
    }
    if w.ai.keller_state == 0 && research == 0 && leave == 0 {
        let (_, _, k) = dominator_stars(w);
        if i64::from(rng.int(0, 1000)) + cfg.reinforce_from <= n
            && f64::from(rng.int(0, 10000)) < k * (100.0 - k)
            && f64::from(rng.int(0, 1000))
                > remap(
                    series_share(w, KELLER),
                    cfg.share_low,
                    cfg.share_high,
                    0.0,
                    1000.0,
                )
        {
            return reinforce_target(v).map(|t| (t, false));
        }
    }
    None
}

/// Звёзды игроков по возрастанию номера (`World::player_stars`).
fn players(w: &World) -> Vec<StarId> {
    w.player_stars()
}

/// Звёзды с домашней планетой игрока (у каждого игрока — своя).
fn home_stars(w: &World) -> Vec<StarId> {
    w.ships
        .values()
        .filter(|s| w.is_player_ship(s))
        .filter_map(|s| w.planets.get(&s.ai.home).map(|p| p.star))
        .collect()
}

/// В звезде есть босс `i` (0 Блазер, 2 Террон) — по списку её кораблей.
fn boss_here(w: &World, i: usize, star: StarId) -> bool {
    let id = w.ai.bosses[i];
    id != 0 && w.ships.get(&id).is_some_and(|b| b.star == star)
}

/// Звезда защищена от Келлера: признак «доминаторы не приходят» или защита скрипта.
fn protected(w: &World, star: StarId) -> bool {
    w.star_protected(star)
}

/// Начальный номер обхода: `((N + зерно галактики) mod 2³²) mod n`.
fn walk_start(w: &World, n: usize) -> usize {
    (w.day.wrapping_add(w.ai.seed as u32) as usize) % n.max(1)
}

/// Кандидат цели атаки.
fn attack_candidate(v: &View, star: StarId, ps: &[StarId]) -> bool {
    let w = v.w;
    let cfg = &w.rules.balance.keller;
    let Some(s) = w.stars.get(&star) else {
        return false;
    };
    let n = f64::from(v.day());
    let r = (1.0 - n / cfg.grace) * cfg.initial_radius + cfg.radius;
    let far = |p: StarId| {
        w.stars
            .get(&p)
            .is_none_or(|q| n > cfg.grace || (s.x - q.x).powi(2) + (s.y - q.y).powi(2) >= r * r)
    };
    s.ai.constellation != FORBIDDEN_CONSTELLATION
        && !boss_here(w, 0, star)
        && !boss_here(w, 2, star)
        && (s.ai.control[0] != SIDE_DOMINATORS || s.ai.battle)
        && ps.iter().all(|&p| far(p))
        && (!s.ai.battle
            || s.ai.control[2] != KELLER
            || s.ai.quest_counts.dominators <= cfg.defenders)
        && !protected(w, star)
}

/// Ступенчатая интерполяция `И` по эффективной сложности: 0 → 1,2; 8 → 1; 16 → 0,7; 24 → 0,5; выше — `0,5 − 0,2·(L −
/// 24)/8`.
fn difficulty_scale(cfg: &crate::balance::Keller, l: f64) -> f64 {
    match l {
        x if x <= 0.0 => cfg.easy,
        x if x <= 8.0 => remap(x, 0.0, 8.0, cfg.easy, cfg.normal),
        x if x <= 16.0 => remap(x, 8.0, 16.0, cfg.normal, cfg.hard),
        x if x <= 24.0 => remap(x, 16.0, 24.0, cfg.hard, cfg.very_hard),
        x => cfg.very_hard - cfg.extra_hard * (x - 24.0) / 8.0,
    }
}

/// Оценка кандидата атаки (меньше — лучше); тяга `F[1, 3]` ГПСЧ Келлера — всегда.
fn attack_score(v: &View, star: StarId, rng: &mut ShipRng, homes: &[StarId]) -> i64 {
    let w = v.w;
    let cfg = &w.rules.balance.keller;
    let round = |x: f64| x.round_ties_even() as i64;
    let mut score: i64 = v
        .star_ids
        .iter()
        .filter(|&&o| o != star)
        .map(|&o| {
            let x = &w.stars[&o];
            let d = v.dist_round(star, o);
            if x.ai.control[0] == SIDE_COALITION && !x.ai.faction {
                d
            } else if x.ai.battle {
                cfg.distance * d
            } else {
                0
            }
        })
        .sum();
    let s = &w.stars[&star];
    if s.ai.battle && s.ai.control[2] != KELLER {
        score *= cfg.battle;
    }
    // Запасённый счёт видов 1…5: только обычный космос, с последнего пересчёта.
    let m = s.ai.quest_counts.regular as f64;
    score = round(score as f64 * remap(m, 1.0, cfg.crowd, cfg.single, cfg.many));
    score = round(score as f64 * rng.real(1.0, cfg.noise));
    let n = f64::from(v.day());
    if homes.contains(&star)
        && n < cfg.home_days * difficulty_scale(&w.rules.balance.keller, levels(w)) + cfg.home_base
    {
        score = HOME_SCORE;
    }
    score
}

/// Выбор цели атаки: обход списка расстояний звезды игрока с `i₀ + 1`, кандидат с наименьшей оценкой (при равенстве —
/// первый по обходу). Партия: расстояние — до звезды ближайшего игрока.
fn attack_target(v: &View, rng: &mut ShipRng) -> Option<StarId> {
    let w = v.w;
    let ps = players(w);
    ps.first()?;
    let list = v.stars_by_dist_any(&ps);
    let homes = home_stars(w);
    let mut i = walk_start(w, list.len());
    let mut best: Option<(i64, StarId)> = None;
    for _ in 0..list.len() {
        i = (i + 1) % list.len();
        let star = list[i];
        if !attack_candidate(v, star, &ps) {
            continue;
        }
        let score = attack_score(v, star, rng, &homes);
        if best.is_none_or(|b| score < b.0) {
            best = Some((score, star));
        }
    }
    best.map(|b| b.1)
}

/// Выбор звезды подкрепления (второй путь, [ДЕК, не проверено]): обход звёзд галактики в порядке списка с `i₀ + 1`;
/// кандидат — звезда доминаторов не серии Келлера (или со своей фракцией) без Блазера и Террона, не защищённая;
/// оценка — по доминаторам звезды не в гипере: Келлера −1, прочих +1; цель — наименьшая неотрицательная.
fn reinforce_target(v: &View) -> Option<StarId> {
    let w = v.w;
    let list = &v.star_ids;
    let mut i = walk_start(w, list.len());
    let mut best: Option<(i64, StarId)> = None;
    for _ in 0..list.len() {
        i = (i + 1) % list.len();
        let star = list[i];
        let s = &w.stars[&star];
        let ok = s.ai.constellation != FORBIDDEN_CONSTELLATION
            && !boss_here(w, 0, star)
            && !boss_here(w, 2, star)
            && s.ai.control[0] == SIDE_DOMINATORS
            && (s.ai.control[2] != KELLER || s.ai.faction)
            && !protected(w, star);
        if !ok {
            continue;
        }
        let score: i64 = w
            .ships
            .in_star(star)
            .filter(|x| !x.hyper && x.look.label == LABEL_DOMINATOR)
            .map(|x| match x.look.dominator {
                Some((_, KELLER)) => -1,
                _ => 1,
            })
            .sum();
        if score >= 0 && best.is_none_or(|b| score < b.0) {
            best = Some((score, star));
        }
    }
    best.map(|b| b.1)
}

/// 1 → 2: обычный уход Келлера из звезды ([`World::leave_star`]) и перенос в конец списка кораблей звезды цели вместе с
/// пристыкованными к нему ([`World::move_to_star`]); прежняя звезда — источник. Приказ, точка и признак гипера — прежние.
pub fn transfer(w: &mut World) {
    if w.ai.keller_state != 1 {
        return;
    }
    let target = w.ai.keller_star;
    let Some(k) = keller_id(w).filter(|_| w.stars.contains_key(&target)) else {
        return;
    };
    let from = w.ships[&k].star;
    if from != target {
        let mut gone = vec![k];
        gone.extend(w.whole_riders(from, k));
        w.leave_star(from, &gone);
        w.move_to_star(k, target);
    }
    w.ai.keller_state = 2;
}

pub fn after_decisions(w: &mut World, star: StarId) {
    let Some(k) = keller_id(w) else {
        return;
    };
    let (here, hyper) = (w.ships[&k].star == star, w.ships[&k].hyper);
    if !here {
        return;
    }
    match w.ai.keller_state {
        2 if w.ai.keller_star == star && !w.cheat_stasis() => open_hole(w, star, k),
        4 if hyper => left_through(w, star, k),
        _ => {}
    }
}

/// 2 → 3: старые дыры вида 0 — в вид 3; новая дыра вида 4 (угол `I[0, 359]`, радиус `I[2000, 3000]`), Келлер — в
/// гипер с приказом «в дыру», число подкреплений `I[1, Round(L/8) + 1] + Round(remap(K; 0 → 12,
/// Round(1,25·L) + 60 → 2))`, подкрепления — по ГПСЧ служебной планеты (копия ГПСЧ Келлера).
fn open_hole(w: &mut World, star: StarId, k: ShipId) {
    let cfg = &w.rules.balance.keller;
    w.ai.keller_state = 3;
    for h in w.holes.values_mut().filter(|h| h.kind == 0) {
        h.kind = 3;
    }
    let mut rng = ShipRng(w.ships[&k].ai.rng);
    // Угол переводится в радианы в одинарной точности: так точка 1 совпадает с сейвом до `f32` (2 из 2; в двойной
    // точности — расхождение в последнем знаке).
    let a = f64::from(rng.int(0, 359) as f32 * (std::f32::consts::PI / 180.0));
    let r = f64::from(rng.int(cfg.hole_min, cfg.hole_max));
    let id =
        w.ai.next_hole
            .max(w.holes.keys().next_back().map_or(1, |x| x + 1));
    w.ai.next_hole = id + 1;
    let point = |x: f64| f64::from(x as f32);
    w.holes.insert(
        id,
        Hole {
            id,
            star1: star,
            x1: point(a.sin() * r),
            y1: point(a.cos() * r),
            star2: star,
            x2: 100_000.0,
            y2: 100_000.0,
            day: w.day as i32,
            kind: MISSION_HOLE,
            graph: super::galaxy::HOLE_GRAPH.into(),
            map: String::new(),
        },
    );
    // В плёнке звезды игрока дыра есть с самого начала.
    if w.film_stars.contains(&star) {
        w.holes_film.push((id, star, None));
    }
    // Агрессия доминаторов: выключены — `Э`.
    let l = f64::from(w.dom_aggro());
    let (_, _, kp) = dominator_stars(w);
    let mut n = rng.int(1, rd(l * cfg.random_ships) + 1)
        + rd(remap(
            kp,
            0.0,
            f64::from(rd(l * cfg.aggro) + cfg.base_share),
            cfg.small_side,
            cfg.large_side,
        ));
    if let dl @ 1..=3 = w.dom_level() {
        n = cfg.team + cfg.team_step * i32::from(dl);
    }
    if let Some(s) = w.ships.get_mut(&k) {
        s.ai.rng = rng.0;
        s.ai.absolute = false;
        s.order = hole_order(id, 0x1_0003);
        (s.hyper, s.planet, s.docked) = (true, None, None);
    }
    reinforcements(w, star, id, rng, n);
}

/// Приказ «в дыру» `hole` со счётчиком `state`.
fn hole_order(hole: u32, state: u32) -> Order {
    Order {
        kind: OrderKind::Hole,
        state,
        obj: hole,
        x: 0.0,
        y: 0.0,
    }
}

/// Подкрепления Келлера: для `k = 1 … n` вид — тяга `I[0, Σ]` генератора служебной планеты `prng` (Бертор исключён),
/// корабль серии Келлер в гипере звезды `star` в точке (0, 0) с приказом «в дыру» и счётчиком `k + 1`. Счётчик звезды
/// «дней без порождения» обнулён.
fn reinforcements(w: &mut World, star: StarId, hole: u32, mut prng: ShipRng, n: i32) {
    let cfg = &w.rules.balance.keller;
    let (_, dom, _) = dominator_stars(w);
    let level = rd(remap(
        dom as f64,
        0.0,
        cfg.force_scale,
        cfg.force_level,
        1.0,
    ));
    for k in 1..=n.max(0) {
        let kind = w.rules.balance.spawn.draw_kind(level, true, &mut prng);
        let seed = w.draw_seed();
        let mut s = w.spawn_dominator(star, seed, kind, KELLER);
        // Звезды-источника у подкрепления нет: `r007tape_A` 361 — 1378…1383 в дыре с 0.
        (s.x, s.y, s.hyper) = (0.0, 0.0, true);
        s.order = hole_order(hole, k as u32 + 1);
        w.add_to_star(s);
    }
    if let Some(st) = w.stars.get_mut(&star) {
        st.days_without_birth = 0;
    }
}

/// 4 → 5: Келлер ушёл в дыру своей звезды — приказ «прыжок» в эту же звезду, не «абсолютный», точка (0, 0), счётчик 2.
fn left_through(w: &mut World, star: StarId, k: ShipId) {
    let hole = w
        .holes
        .values()
        .any(|h| h.kind == MISSION_HOLE && h.star1 == star);
    if !hole {
        return;
    }
    if let Some(s) = w.ships.get_mut(&k) {
        s.ai.absolute = false;
        s.order = Order {
            kind: OrderKind::Jump,
            state: 2,
            obj: star,
            x: 0.0,
            y: 0.0,
        };
    }
    w.ai.keller_state = 5;
}

/// 3 → 4: решение Келлера в обычном космосе. Пора уходить — звезда исследования есть и не эта, или `N mod
/// Round(remap(T; 2 → 5, 7 → b + 30)) = 0`, или корпус < 1300, или игрок здесь (где бы ни был, или летит сюда) при
/// `T < 7` и доле звёзд коалиции (целый процент) < 70 %. `b` = 30, если звёзд доминаторов меньше двух и ни один игрок не
/// летает в обычном космосе этой звезды, иначе 1: место игрока на `b` влияет, а его приказ — нет. Тогда при дыре вида 4 в звезде и (день дыры + 3 ≤ N и (нет исследования или корпус < 700)
/// или звезда исследования не эта) — номер дыры и её точка: приказ «в дыру» (точка дыры — в полях приказа, как в
/// сейве), состояние 4.
pub fn hole_to_leave(v: &View, s: &Ship) -> Option<(u32, (f64, f64))> {
    let w = v.w;
    let cfg = &w.rules.balance.keller;
    let n = i64::from(v.day());
    let research = turn(w, 5);
    let away = research != 0 && research != i64::from(s.star);
    let hull = v.hull_points(s).map_or(i32::MAX, |(_, hp)| hp);
    let player_here =
        w.ships.values().filter(|x| w.is_player_ship(x)).any(|x| {
            x.star == s.star || (x.order.kind == OrderKind::Jump && x.order.obj == s.star)
        });
    let player_flies = w
        .ships
        .values()
        .any(|x| w.is_player_ship(x) && x.star == s.star && v.in_space(x));
    let (all, dom, _) = dominator_stars(w);
    let b = if dom < cfg.last_stars && !player_flies {
        cfg.slow
    } else {
        1.0
    };
    let period = i64::from(rd(remap(
        f64::from(v.tech),
        cfg.tech_low,
        cfg.tech_high,
        cfg.early,
        b + cfg.late,
    )))
    .max(1);
    let coal = w
        .stars
        .values()
        .filter(|x| !x.ai.faction && x.ai.control[0] == SIDE_COALITION)
        .count() as f64;
    let due = away
        || n % period == 0
        || hull < cfg.retreat_hp
        || (player_here
            && v.tech < cfg.retreat_tech
            && f64::from(rd(coal * 100.0 / (all.max(1) as f64))) < cfg.coalition);
    if !due {
        return None;
    }
    let h = mission_hole(w, s.star)?;
    let ripe = i64::from(h.day) + cfg.stay <= n && (research == 0 || hull < cfg.research_hp);
    (ripe || away).then_some((h.id, h.point(h.side_in(s.star))))
}

/// Дыра миссии Келлера в звезде `star`: первая по списку дыр галактики дыра вида 4, у которой одна из двух
/// звёзд — `star`. Её берут и уход, и кружение.
pub fn mission_hole(w: &World, star: StarId) -> Option<&Hole> {
    w.holes
        .values()
        .find(|h| h.kind == MISSION_HOLE && (h.star1 == star || h.star2 == star))
}

/// Снятие дыр: вид 3; вид 1 и `N − день > 200`;
/// вид 4 при состоянии 5 и `N − день > Round(remap(T; 2 → 1, 7 → 10))`; вид 4 при погибшем Келлере — если в списках
/// звёзд дыры никто не держит приказ «в дыру» с ней. Снята дыра вида 4 — состояние миссии := 0.
pub fn drop_holes(w: &mut World) {
    if !w.ships.values().any(|s| w.is_player_ship(s)) {
        return;
    }
    let old = old_hole(w);
    let mid = w.hole_mid_star;
    let gone: Vec<(u32, i32)> = w
        .holes
        .values()
        .filter(|h| mid.is_none_or(|m| h.star1 != m && h.star2 != m))
        .filter(|h| old(h.kind, h.day))
        .filter(|h| !hole_held(w, h))
        .map(|h| (h.id, h.kind))
        .collect();
    remove_holes(w, &gone);
}

/// Условие возраста снятия (Б2): вид 3; вид 1 и `N − день > 200`; вид 4 при состоянии 5 и
/// `N − день > Round(remap(T; 2 → 1, 7 → 10))` или при погибшем Келлере.
fn old_hole(w: &World) -> impl Fn(i32, i32) -> bool + use<> {
    let cfg = &w.rules.balance.keller;
    let t = f64::from(crate::shopdata::tech_level(w));
    let keep = i64::from(rd(remap(t, cfg.tech_low, cfg.tech_high, 1.0, cfg.keep)));
    let dead = keller_id(w).is_none();
    let life = cfg.normal_life;
    let state5 = w.ai.keller_state == 5;
    let n = i64::from(w.day);
    move |kind, day| match kind {
        MISSION_HOLE => (state5 && n - i64::from(day) > keep) || dead,
        3 => true,
        1 => n - i64::from(day) > life,
        _ => false,
    }
}

/// Дыру держит корабль её звёзд с приказом «в дыру» с ней — и ушедший в неё, пока он в гипере.
fn hole_held(w: &World, h: &Hole) -> bool {
    w.ships.values().any(|s| {
        (s.star == h.star1 || s.star == h.star2)
            && s.order.kind == OrderKind::Hole
            && s.order.obj == h.id
    })
}

/// Снятие посреди суток звезды сюжетного игрока: дыры с одной из звёзд — `star`, на шаге
/// `шагов div 4`. Вызов — после движения её суток; `start` — вид и день дыр звезды в начале суток, `entered` — дыры, в
/// которые за сутки вошли. Вошедший — и до, и после шага снятия — держит дыру: она нужна ему для выхода и снимается в сутки, когда он вышел. Прежде ранний вход дыру не держал, и корабль оставался в точке входа. Итог — снятые дыры (номер, вид).
pub fn drop_holes_mid(
    w: &mut World,
    start: &std::collections::BTreeMap<u32, (i32, i32)>,
    entered: &[u32],
) -> Vec<(u32, i32)> {
    let old = old_hole(w);
    let mut gone = Vec::new();
    for (&id, &(kind, day)) in start {
        let Some(h) = w.holes.get(&id) else {
            continue;
        };
        if !entered.contains(&id) && !hole_held(w, h) && old(kind, day) {
            gone.push((id, h.kind));
        }
    }
    remove_holes(w, &gone);
    w.holes_mid.extend(gone.iter().map(|g| g.0));
    gone
}

/// Убрать дыры; снята дыра вида 4 — состояние миссии := 0.
fn remove_holes(w: &mut World, gone: &[(u32, i32)]) {
    for &(id, kind) in gone {
        w.holes.remove(&id);
        if kind == MISSION_HOLE {
            w.ai.keller_state = 0;
        }
    }
}
