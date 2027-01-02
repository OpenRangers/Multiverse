//! «Невидимый прогресс» кораблей ИИ: корабль, которого
//! игрок давно не видел, получает то, что заработал бы сам, — деньги, улучшение снаряжения, лишнее орудие, победы, очки
//! звания, опыт, награды. Тяги — ГПСЧ корабля по месту в его сутках, условия слева направо с коротким замыканием; у
//! рейнджера опыт за «невидимую» победу над доминатором — из генератора галактики.
//!
//! Где зовётся (`stay.rs`, `mod.rs`): торговец и пират — на посадке после покупки, перед тренировкой; рейнджер — на
//! планете после покупки, у станции до починки, в обычном космосе при `(зерно + N) mod 53 = 0` первым делом после общей
//! части суток; воин — на планете и у станции до починки.
//!
//! Рейнджер под управлением сценария пропускает обычные шаги суток, включая прогресс.
//! Новая партия — [`World::newgame_progress`].

use super::Patch;
use super::overload::{self, Overload};
use super::rng::ShipRng;
use super::trade::Trade;
use super::view::*;
use crate::model::*;
use crate::money::Size;
use crate::rank::{PIRATE, WARRIOR};

/// Где идёт прогресс: на планете (её владелец — раса наград), у станции, в обычном космосе.
#[derive(Clone, Copy)]
pub(super) enum Place<'a> {
    Planet(&'a Planet),
    Station,
    Space,
}

/// Итог прогресса в корабль: прибавки денег и опыта (общий и свободный, без деления — кроме опыта за доминатора),
/// новые звание, очки, победы и награды; снаряжение, если менялось; счётчик номеров предметов и генератор галактики
/// после.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub money: i64,
    pub exp: i64,
    pub rank: (u8, u32),
    pub pirate_rank: (u8, u32),
    pub wins: [i32; 7],
    pub system_wins: [u16; 4],
    pub rewards: (Vec<u8>, i32),
    pub equipment: Option<Vec<GearItem>>,
    pub next_item_id: u32,
    pub galaxy_rng: Option<u32>,
    /// Была оптимизация трюма (лишнее орудие): показатели корабля пересчитываются и при прежнем снаряжении.
    pub optimized: bool,
}

impl Progress {
    /// Опыт, звание, победы, награды — до записи тренировки (`Patch::nodes_in` после прогресса уже включает опыт).
    pub fn apply_state(&self, s: &mut Ship) {
        s.ai.exp += self.exp;
        s.ai.free_exp += self.exp;
        (s.ai.rank, s.ai.rank_points) = self.rank;
        (s.ai.pirate_rank, s.ai.pirate_points) = self.pirate_rank;
        s.ai.wins = self.wins;
        s.ai.system_wins = self.system_wins;
        (s.ai.rewards, s.ai.rewards_visible) = self.rewards.clone();
    }

    /// Деньги и снаряжение — в конце записи итога суток (поверх покупки).
    pub fn apply_goods(&self, s: &mut Ship) {
        s.ai.money = (i64::from(s.ai.money) + self.money).clamp(0, i64::from(u32::MAX)) as u32;
        if let Some(eq) = &self.equipment {
            s.gear.equipment = eq.clone();
            World::sync_hull_look(s);
            s.ai.speed_recalc = true;
        }
    }
}

/// Общие величины прогресса.
struct Ctx<'v, 'w> {
    v: &'v View<'w>,
    /// Игрок 1.
    player: &'v Ship,
    galaxy: Option<ShipRng>,
    overload: Option<Overload>,
    trade: Option<Trade>,
    next_id: u32,
    money: i64,
    exp: i64,
    optimized: bool,
}

impl Ctx<'_, '_> {
    fn record_sale(&mut self, ship: &mut Ship, mut after: Trade) {
        self.money += i64::from(after.money) - i64::from(ship.ai.money);
        after.money = self
            .trade
            .as_ref()
            .map_or(ship.ai.money, |trade| trade.money);
        ship.ai.cargo = after.cargo;
        ship.gear.cargo = after.weight;
        self.trade = Some(after);
    }

    fn strength_share(&self, s: &Ship) -> f64 {
        remembered_strength_share(self.v, s)
    }

    fn wealth_share(&self, s: &Ship) -> f64 {
        f64::from(self.v.w.ship_measures(s).wealth_share)
    }

    fn big(&self) -> i64 {
        self.v.w.galaxy_money(Size::Big, 2)
    }

    /// Опыт `Iг[a, b]` генератора галактики — целиком, как весь опыт прогресса.
    fn galaxy_exp(&mut self, a: i32, b: i32) {
        let g = self.galaxy.get_or_insert(ShipRng(self.v.galaxy_rng()));
        self.exp += i64::from(g.int(a, b));
    }

    /// Опыт без деления.
    fn plain_exp(&mut self, e: i64) {
        self.exp += e;
    }
}

pub(super) fn remember_turn_start(v: &View, s: &mut Ship, p: &Patch) {
    if let Some(measures) = turn_start_measures(|x| v.measure(x), s, p) {
        s.ai.measures = Some(measures);
    }
}

fn turn_start_measures(
    measure: impl Fn(&Ship) -> crate::aidata::ShipMeasures,
    s: &Ship,
    p: &Patch,
) -> Option<crate::aidata::ShipMeasures> {
    if p.last_day.is_none() || s.ai.drone.is_some() {
        return None;
    }
    let measures = if p.arranged.is_some() || p.artifacts.is_some() || p.overload.is_some() {
        let mut arranged = s.clone();
        if let Some(eq) = &p.arranged {
            arranged.gear.equipment.clone_from(eq);
        }
        // Раскладка артефактов при 0 мест или занятых защищёнными показателей не пересчитывает, но
        // у корабля с артефактами их пересчитает п. 7 той же общей части:
        // итог суток — всегда по новому набору.
        if let Some(artifacts) = &p.artifacts {
            arranged.gear.artifacts.clone_from(artifacts);
        }
        if let Some(overload) = &p.overload {
            overload.apply(&mut arranged);
        }
        measure(&arranged)
    } else {
        measure(s)
    };
    Some(measures)
}

pub(super) fn decision_recalculates(p: &Patch) -> bool {
    p.bought.is_some()
        || p.trade.is_some()
        || p.nodes_in.is_some()
        || p.afterburner.is_some()
        || p.refresh
        || (p.progress.as_ref()).is_some_and(|a| a.equipment.is_some() || a.optimized)
}

pub(crate) fn remember_world_turn(w: &mut World, id: ShipId, p: &Patch) {
    if let Some(measures) =
        (w.ships.get(&id)).and_then(|s| turn_start_measures(|x| w.measure_ship(x), s, p))
    {
        w.ships.get_mut(&id).expect("корабль есть").ai.measures = Some(measures);
    }
}

pub(super) fn before_droid(v: &View, ship: &mut Ship, rerun: bool) {
    if !rerun && ship.ai.drone.is_none() {
        ship.ai.measures = Some(v.measure(ship));
    }
}

/// Очки звания коалиции `+p` и попытка повышения (`can_promote`).
fn coalition_points(rank: &crate::balance::Rank, t: &mut Ship, p: u32) {
    t.ai.rank_points += p.min(rank.need_points(t));
}

fn promote(rank: &crate::balance::Rank, t: &mut Ship) {
    if rank.can_promote(t) {
        t.ai.rank += 1;
        t.ai.rank_points = 0;
    }
}

fn pirate_promote(rank: &crate::balance::Rank, t: &mut Ship) {
    let r = usize::from(t.ai.pirate_rank);
    if r < 7
        && rank
            .pirate_thresholds
            .get(r)
            .is_some_and(|&x| t.ai.pirate_points >= x)
    {
        t.ai.pirate_rank += 1;
        t.ai.pirate_points = 0;
    }
}

/// Награда: раса — **раса** планеты (не владелец: на пиратской планете
/// владелец 7), виды `kinds`; `kill` — жертва вероломства (`None` — любая). `regress_menu_A` 306: пират 579 на пиратской
/// планете 318 расы 1 — пеленгская награда 16.
fn award(v: &View, t: &mut Ship, p: &Planet, kinds: &[&str], kill: Option<&str>) {
    let race = u8::try_from(p.race).unwrap_or(6);
    if let Some(n) = v.w.choose_reward_of(t, race, kinds, kill) {
        crate::rewards::push_reward(t, n);
    }
}

/// Преобладающая карьера рейнджера по статусам: 0 торговец, 1 пират, 2 воин (при равенстве — раньше по порядку).
pub(super) fn main_career(s: &Ship) -> usize {
    let [t, p, w] = s.ai.career;
    if t >= p && t >= w {
        0
    } else if p >= w {
        1
    } else {
        2
    }
}

impl World {
    /// «Невидимый прогресс» новой партии: каждый рейнджер
    /// списка, кроме первого (игрока), — `k = I[0, 1000]` своего генератора, затем `Round(remap(k; 0, 1000; 5, 50))`
    /// шагов подряд; место — его планета, иначе обычный космос. Итоги шагов — сразу в корабль и мир.
    pub fn newgame_progress(&mut self) {
        let ids: Vec<ShipId> = self.ai.ranger_ids.iter().skip(1).copied().collect();
        for id in ids {
            let Some(mut s) = self.ships.get(&id).cloned() else {
                continue;
            };
            let mut rng = ShipRng(s.ai.rng);
            let k = rng.int(0, 1000);
            let n = crate::econ::remap(
                f64::from(k),
                0.0,
                1000.0,
                self.rules.balance.catch_up.start_min,
                self.rules.balance.catch_up.start_max,
            )
            .round_ties_even() as i32;
            for _ in 0..n {
                let mut patch = Patch::default();
                let t = {
                    let v = View::new(self);
                    let planet = s.planet.and_then(|p| self.planets.get(&p));
                    let place = planet.map_or(Place::Space, Place::Planet);
                    run(&v, &s, place, &mut rng, &mut patch)
                };
                let Some(mut t) = t else {
                    break;
                };
                for (k, a) in patch.activity.iter().enumerate() {
                    if *a > 0 {
                        crate::rank::add_activity(&mut t, k, *a);
                    }
                }
                if let Some(p) = &patch.progress {
                    self.ai.next_item_id = self.ai.next_item_id.max(p.next_item_id);
                    if let Some(g) = p.galaxy_rng {
                        self.ai.rng = g;
                    }
                }
                World::sync_hull_look(&mut t);
                if let Some(after) = &patch.overload {
                    self.ships.insert(id, t.clone());
                    self.overload_out(id, after);
                }
                s = t;
            }
            s.ai.rng = rng.0;
            self.ships.insert(id, s);
        }
    }
}

/// Прогресс рейнджера в обычном космосе зовётся, если `(зерно + N) mod 53 = 0`.
pub(super) fn space_due(v: &View, s: &Ship) -> bool {
    (s.seed as i32).wrapping_add(v.day() as i32) % v.w.rules.balance.catch_up.cycle == 0
}

/// На время решения меняем только рабочую копию. В мир результат попадёт один раз через Patch.
pub(super) fn in_space(v: &mut View, s: &mut Ship, rng: &mut ShipRng, patch: &mut Patch) {
    if space_due(v, s)
        && let Some(after) = run(v, s, Place::Space, rng, patch)
    {
        *s = after;
        if let Some(p) = &mut patch.progress {
            // Дальше дерево решает уже с этими деньгами: выкуп и наём пишут остаток целиком, прибавка поверх него легла
            // бы второй раз.
            if p.money != 0 {
                patch.money = Some(s.ai.money);
                p.money = 0;
            }
            v.set_item_counter(v.next_item_id().max(p.next_item_id));
            if let Some(g) = p.galaxy_rng {
                v.set_galaxy_rng(g);
            }
        }
    }
}

/// «Невидимый прогресс» корабля `s` в месте `place`. Итог — в `patch.progress`
/// (и прибавки активности — в `patch.activity`), возвращается корабль после прогресса; выход сразу — `None`, тяг нет.
pub(super) fn run(
    v: &View,
    s: &Ship,
    place: Place,
    rng: &mut ShipRng,
    patch: &mut Patch,
) -> Option<Ship> {
    if s.human || s.player.is_some() {
        return None;
    }
    let player = crate::scripts::script_player(v.w).and_then(|id| v.ship(id))?;
    let limit = if s.look.label == LABEL_RANGER {
        v.w.rules.balance.catch_up.ranger_delay
            * v.w.rules.balance.difficulty.term(v.w.ai.difficulty[7])
    } else {
        v.w.rules.balance.catch_up.ship_delay
    };
    if f64::from(s.ai.no_player_days) < limit {
        return None;
    }
    if s.look.label == LABEL_RANGER && (0..3).all(|c| v.w.series_closed(c)) {
        return None;
    }
    let next_id = patch.next_item_id(v);
    let galaxy = patch.offers.last().map(|o| ShipRng(o.galaxy_rng));
    let mut c = Ctx {
        v,
        player,
        galaxy,
        overload: None,
        trade: patch.trade.clone(),
        next_id,
        money: 0,
        exp: 0,
        optimized: false,
    };
    let galaxy_before = c.galaxy;
    let mut t = s.clone();
    if let Some(artifacts) = &patch.artifacts {
        t.gear.artifacts.clone_from(artifacts);
    }
    if !matches!(place, Place::Space) {
        t.ai.measures = Some(v.measure(&t));
    }
    let mut act = [0u8; 3];
    match s.look.label {
        LABEL_RANGER => ranger(&mut c, &mut t, place, rng, &mut act),
        LABEL_TRANSPORT => trader(&mut c, &mut t, place, rng),
        LABEL_PIRATE => pirate(&mut c, &mut t, place, rng),
        LABEL_MILITARY => warrior(&mut c, &mut t, place, rng),
        _ => return None,
    }
    for (k, n) in act.iter().enumerate() {
        patch.activity[k] = patch.activity[k].saturating_add(*n);
    }
    let galaxy_rng = c.galaxy.filter(|g| Some(*g) != galaxy_before).map(|g| g.0);
    if let Some(mut after) = c.overload {
        after.equipment = t.gear.equipment.clone();
        after.artifacts = t.gear.artifacts.clone();
        after.worn = true;
        if let Some(before) = patch.overload.take() {
            after.after(before);
        }
        patch.overload = Some(after);
    }
    if t.gear.artifacts != s.gear.artifacts {
        patch.artifacts = Some(t.gear.artifacts.clone());
    }
    patch.to_destroy |= t.ai.to_destroy;
    patch.trade = c.trade;
    patch.progress = Some(Progress {
        money: c.money,
        exp: c.exp,
        rank: (t.ai.rank, t.ai.rank_points),
        pirate_rank: (t.ai.pirate_rank, t.ai.pirate_points),
        wins: t.ai.wins,
        system_wins: t.ai.system_wins,
        rewards: (t.ai.rewards.clone(), t.ai.rewards_visible),
        equipment: (t.gear.equipment != s.gear.equipment).then(|| t.gear.equipment.clone()),
        next_item_id: c.next_id,
        galaxy_rng,
        optimized: c.optimized,
    });
    t.ai.money = (i64::from(t.ai.money) + c.money).clamp(0, i64::from(u32::MAX)) as u32;
    patch.wear_log.append(&mut t.ai.wear_log);
    let surrendered = t.ai.nodes != s.ai.nodes || t.ai.exp != s.ai.exp;
    t.ai.exp += c.exp;
    t.ai.free_exp += c.exp;
    if surrendered {
        patch.nodes_in = Some(super::buy::NodesIn::of(&t));
    }
    Some(t)
}

/// Прогресс в начале дел (воин, рейнджер у станции): итог сразу в корабль, дальше дела идут от него — снаряжение и
/// деньги уходят в итог покупки (как сдача протоплазмы флагмана), в `Progress` остаются опыт, звание, победы, награды.
pub(super) fn run_early(
    v: &View,
    s: &Ship,
    place: Place,
    rng: &mut ShipRng,
    patch: &mut Patch,
) -> Option<Ship> {
    let t = run(v, s, place, rng, patch)?;
    let p = patch.progress.as_mut()?;
    if p.money != 0 || p.equipment.is_some() {
        patch.bought = Some(super::buy::Bought {
            equipment: t.gear.equipment.clone(),
            artifacts: None,
            nodes_in: None,
            money: t.ai.money,
            wealth: s.ai.wealth,
            smooth: s.ai.smooth,
            next_item_id: p.next_item_id,
            bought: Vec::new(),
            sold: Vec::new(),
            taken: Vec::new(),
            wear_log: Default::default(),
        });
        p.money = 0;
        p.equipment = None;
    }
    Some(t)
}

fn ranger(c: &mut Ctx, t: &mut Ship, place: Place, rng: &mut ShipRng, act: &mut [u8; 3]) {
    let extra = &c.v.w.rules.balance.catch_up;
    let rates = &c.v.w.rules.balance.npc_progress;
    let v = c.v;
    let n = v.day();
    let share = c.wealth_share(t);
    let player_share = c.wealth_share(c.player);
    let (a, b) = [
        (rates.need_wealth0, rates.need_strength0),
        (rates.need_wealth1, rates.need_strength1),
        (rates.need_wealth2, rates.need_strength2),
    ][usize::from(t.ai.preference.min(2))];
    let measures = v.w.ship_measures(t);
    let need = f64::from(measures.average_share) < a || f64::from(measures.strength_share) < b;
    // `D` — готовый счёт звезды по видам, а не обход её списка.
    let doms = (v.w.stars.get(&t.star)).is_some_and(|st| st.ai.ship_counts[0] > 0);
    let (pp, r) = v.w.rating_place(c.player.id);
    let (own_place, _) = v.w.rating_place(t.id);
    let top3 = pp < r / extra.top;
    let seed = t.seed as i32;
    // 1. Повышение.
    if rng.unit() < rates.promote {
        promote(&c.v.w.rules.balance.rank, t);
    }
    // 2. Деньги.
    if t.ai.money < rates.money_limit && rng.unit() < rates.money && rng.real(0.0, 1.0) > share {
        let pr = (player_share * 100.0).round_ties_even() as i64;
        let size = match pr {
            ..=60 => Size::Average,
            61..=90 => Size::Big,
            _ => Size::Huge,
        };
        c.money += v.w.galaxy_money(size, 2);
    }
    // 3. Деньги или снаряжение.
    if (rng.unit() < rates.help && (need || rng.unit() < rates.help_rich))
        || rng.unit() < rates.help_any
    {
        if rng.real(0.0, rates.money_roll) > share
            && i64::from(t.ai.money) + c.money < rates.money_cap
        {
            c.money += c.big();
        } else if (need && rng.unit() < rates.improve_poor) || rng.unit() < rates.improve_any {
            improve_once(c, t, rng);
        }
    }
    // 4. Лишнее орудие.
    if rng.unit() < rates.weapon && (need || rng.unit() < rates.weapon_rich) {
        let ps = c.strength_share(c.player);
        let own = c.strength_share(t);
        extra_weapon(c, t, rng, ps, own);
    }
    // 5. Победа над доминатором.
    let dom = (doms && rng.unit() < c.v.w.rules.balance.progress.dominator)
        || (doms && top3 && rng.unit() < c.v.w.rules.balance.progress.leader)
        || (n < c.v.w.rules.balance.progress.early
            && (rng.unit() < rates.early_win
                || (seed % rates.early_seed == 0 && rng.unit() < rates.early_extra)));
    if dom {
        t.ai.wins[0] += 1;
        t.ai.wins[2] += 1;
        t.ai.system_wins[0] = t.ai.system_wins[0].saturating_add(1);
        let pts = rng.int(rates.dom_points_min, rates.dom_points_max) as u32;
        c.v.w.rules.balance.rank.add_rank_points(t, pts);
        c.galaxy_exp(rates.dom_exp_min, rates.dom_exp_max);
        act[WARRIOR] = act[WARRIOR].saturating_add(extra.dom_activity);
        let d = t.ai.wins[2];
        if n < c.v.w.rules.balance.progress.early
            && ((d % rates.liberation_roll == 0 && rng.unit() < rates.liberation_chance)
                || d % rates.liberation_period == 0)
        {
            t.ai.wins[3] += 1;
            c.v.w
                .rules
                .balance
                .rank
                .add_rank_points(t, c.v.w.rules.balance.rank.liberation_points);
            c.galaxy_exp(rates.liberate_exp_min, rates.liberate_exp_max);
            let race = (rng.0 % 5) as u8;
            if let Some(k) =
                v.w.choose_reward_of(t, race, &["ForLiberationSystem"], None)
            {
                crate::rewards::push_reward(t, k);
            }
        }
    } else if rng.unit() < rates.pirate_win
        && (main_career(t) != PIRATE || rng.unit() < rates.pirate_fights_own)
    {
        // 6. Победа над пиратом.
        pirate_wins(
            &c.v.w.rules.balance.catch_up,
            t,
            rng,
            &c.v.w.rules.balance.rank,
        );
        act[WARRIOR] = act[WARRIOR].saturating_add(extra.pirate_activity);
    } else if rng.unit() < rates.piracy
        && (main_career(t) == PIRATE || rng.unit() < rates.piracy_other)
    {
        // 7. Пиратство.
        t.ai.wins[0] += 1;
        act[PIRATE] = act[PIRATE].saturating_add(if t.ai.preference == 1 { 2 } else { 1 });
    }
    // 8. Опыт.
    if rng.unit() < rates.experience
        || (top3
            && (pp < own_place || rng.unit() < rates.leader_ahead)
            && rng.unit() < rates.leader_exp)
        || (n < rates.early_day && rng.unit() < rates.early_exp)
    {
        let k = crate::econ::remap(pp as f64, 1.0, r as f64, 0.0, 100.0).round_ties_even();
        let e = if k <= rates.leader_cut {
            rng.int(rates.exp_min, rates.leader_exp_max)
        } else {
            rng.int(rates.exp_min, rates.exp_max)
        };
        c.plain_exp(i64::from(e));
        if doms {
            c.plain_exp(i64::from(rng.int(rates.exp_min, rates.exp_max)));
        }
    }
    // 9. Звание отстающему.
    if t.ai.rank < rates.catch_rank && c.player.ai.rank > t.ai.rank + 1 && rng.unit() < rates.catch
    {
        let pts = rng.int(rates.catch_min, rates.catch_max) as u32;
        c.v.w.rules.balance.rank.add_rank_points(t, pts);
        t.ai.wins[0] += extra.wins;
        t.ai.wins[1] += extra.wins;
    }
    // 10. На планете — награда и лишнее орудие.
    if let Place::Planet(p) = place {
        let pn = c.player.ai.rewards.len();
        let rn = t.ai.rewards.len();
        let none = rn == 0;
        let doms_won = usize::try_from(t.ai.wins[2] / rates.award_wins).unwrap_or(0);
        if (pn > 0 && (none || rn < pn.min(rates.award_limit)) && rng.unit() < rates.award_below)
            || (pn > 0 && (none || pn + rates.award_lead > rn) && rng.unit() < rates.award_close)
            || (pn == 0 && (none || rn < rates.award_alone_limit) && rng.unit() < rates.award_alone)
            || ((none || doms_won > rn) && rng.unit() < rates.award_dominators)
        {
            let kinds: &[&str] = match main_career(t) {
                0 => &[
                    "ForAccomplishment",
                    "ForSecretMission",
                    "ForCowardice",
                    "ForPlanetBattle",
                ],
                1 => &[
                    "ForAccomplishment",
                    "ForSecretMission",
                    "ForCowardice",
                    "ForPlanetBattle",
                    "ForPerfidy",
                ],
                _ => &["ForAccomplishment", "ForSecretMission", "ForPlanetBattle"],
            };
            award(v, t, p, kinds, None);
        }
        let tu = crate::shopdata::tech_level(v.w);
        let ps = c.strength_share(c.player);
        let own = c.strength_share(t);
        if tu > rates.planet_tech
            && rng.unit() < rates.planet_gun
            && (tu > rates.planet_always || rng.unit() < rates.planet_low)
            && ((ps > rates.player_strong && own < rates.planet_weak)
                || own < rates.planet_very_weak)
        {
            extra_weapon(c, t, rng, ps, own);
        }
    }
}

fn pirate_wins(
    rules: &crate::balance::CatchUp,
    t: &mut Ship,
    rng: &mut ShipRng,
    rank: &crate::balance::Rank,
) {
    let win = |t: &mut Ship| {
        t.ai.wins[0] += 1;
        t.ai.wins[1] += 1;
        rank.add_rank_points(t, rank.pirate_points);
    };
    win(t);
    if rng.unit() < rules.pirate_extra {
        win(t);
    }
}

fn trader(c: &mut Ctx, t: &mut Ship, place: Place, rng: &mut ShipRng) {
    let extra = &c.v.w.rules.balance.catch_up;
    let rates = &c.v.w.rules.balance.npc_progress;
    if rng.unit() < rates.trader_exp {
        let x = t
            .seed
            .wrapping_add(c.v.day() / extra.trader_cycle)
            .wrapping_add(789);
        c.plain_exp(extra.exp_base + i64::from(x % extra.exp_span));
    }
    if c.player.ai.rank > t.ai.rank && rng.unit() < rates.trader_promote && t.ai.rank < rates.limit
    {
        let pts = rng.int(rates.points_min, rates.points_max) as u32;
        coalition_points(&c.v.w.rules.balance.rank, t, pts);
        promote(&c.v.w.rules.balance.rank, t);
    }
    let rn = t.ai.rewards.len();
    if rng.unit() < rates.trader_award
        && (rn == 0 || rates.awards_per_rank * usize::from(t.ai.rank) > rn)
        && let Place::Planet(p) = place
    {
        let kinds: &[&str] = match t.ai.sub_kind {
            1 => &["ForAccomplishment"],
            // Дипломат — подвиг…вероломство по порядку видов наград, без планетарного боя (`regress_menu_A` 305, 311:
            // дипломаты 530 и 1264 — награды 33 и 20 только при этом наборе).
            2 => &[
                "ForAccomplishment",
                "ForSecretMission",
                "ForCowardice",
                "ForPerfidy",
            ],
            _ => &["ForAccomplishment", "ForCowardice"],
        };
        award(c.v, t, p, kinds, None);
    }
}

fn pirate(c: &mut Ctx, t: &mut Ship, place: Place, rng: &mut ShipRng) {
    let extra = &c.v.w.rules.balance.catch_up;
    let rates = &c.v.w.rules.balance.npc_progress;
    let v = c.v;
    let share = c.wealth_share(t);
    let ss = c.strength_share(t);
    let avg = f64::from(v.w.ship_measures(t).average_share);
    let rn = t.ai.rewards.len();
    let room = rn == 0 || rates.awards_per_rank * (usize::from(t.ai.rank) + 1) > rn;
    let planet = match place {
        Place::Planet(p) => Some(p),
        _ => None,
    };
    let money_or_improve = |c: &mut Ctx, t: &mut Ship, rng: &mut ShipRng| {
        if rng.real(0.0, rates.money_roll) > share
            && i64::from(t.ai.money) + c.money < rates.money_cap
        {
            c.money += c.big();
        } else {
            improve_once(c, t, rng);
        }
    };
    if t.owner == OWNER_PIRATES && t.look.pirate_kind != 0 {
        let d0 = f64::from(v.w.ai.difficulty[0]);
        let war = f64::from(v.w.ai.war[1]);
        let pf = (d0 * rates.clan_difficulty + rates.clan_base)
            * crate::speed::lerp_clamped(war, -10.0, rates.clan_war_low, 10.0, rates.clan_war_high);
        let sf = d0 * rates.clan_strength_step + rates.clan_strength_base;
        if rates.clan_help * pf > rng.unit()
            && (rates.clan_poor * sf > ss || rng.unit() < rates.clan_help_any)
        {
            money_or_improve(c, t, rng);
        }
        if rates.clan_gun * pf > rng.unit()
            && (rates.clan_weak * sf > ss
                || rates.clan_need * sf > avg
                || rates.clan_gun_any * pf > rng.unit())
        {
            let ps = c.strength_share(c.player);
            extra_weapon(c, t, rng, ps, ss);
        }
        if rates.clan_exp * pf > rng.unit() {
            c.plain_exp(extra.exp_base + i64::from(rng.0 % extra.exp_span));
        }
        if c.player.ai.pirate_rank > t.ai.pirate_rank
            && rng.unit() < rates.pirate_promote
            && t.ai.pirate_rank < rates.limit
        {
            let pts = rng.int(rates.pirate_points_min, rates.pirate_points_max) as u32;
            coalition_points(&c.v.w.rules.balance.rank, t, pts);
            pirate_promote(&c.v.w.rules.balance.rank, t);
        }
        if rng.unit() < rates.clan_award
            && let Some(p) = planet
            && room
        {
            award(
                v,
                t,
                p,
                &["ForAccomplishment", "ForSecretMission", "ForPerfidy"],
                None,
            );
        }
        return;
    }
    if rng.unit() < rates.pirate_help
        && (ss < rates.pirate_poor || rng.unit() < rates.pirate_help_any)
    {
        money_or_improve(c, t, rng);
    }
    if rng.unit() < rates.pirate_gun
        && (ss < rates.pirate_weak || avg < rates.pirate_need || rng.unit() < rates.pirate_gun_any)
    {
        let ps = c.strength_share(c.player);
        extra_weapon(c, t, rng, ps, ss);
    }
    if rng.unit() < rates.pirate_exp {
        c.plain_exp(i64::from(
            rng.int(rates.pirate_exp_min, rates.pirate_exp_max),
        ));
    }
    if t.owner == OWNER_PIRATES
        && c.player.ai.pirate_rank > t.ai.pirate_rank
        && rng.unit() < rates.pirate_promote
        && t.ai.pirate_rank < rates.limit
    {
        let pts = rng.int(rates.pirate_points_min, rates.pirate_points_max) as u32;
        coalition_points(&c.v.w.rules.balance.rank, t, pts);
        pirate_promote(&c.v.w.rules.balance.rank, t);
    }
    if c.player.ai.rank > t.ai.rank
        && rng.unit() < rates.pirate_coalition
        && t.ai.rank < rates.limit
    {
        let pts = rng.int(rates.points_min, rates.points_max) as u32;
        coalition_points(&c.v.w.rules.balance.rank, t, pts);
        promote(&c.v.w.rules.balance.rank, t);
    }
    if rng.unit() < rates.pirate_award
        && let Some(p) = planet
        && room
    {
        award(
            v,
            t,
            p,
            &[
                "ForAccomplishment",
                "ForSecretMission",
                "ForCowardice",
                "ForPlanetBattle",
                "ForPerfidy",
            ],
            // Вероломство прочего пирата — только над транспортом (`regress_menu_A` 306, 318: пираты 579 и 830 —
            // награды 16 и 39 только с жертвой «транспорт»).
            Some("Transport"),
        );
    }
}

fn warrior(c: &mut Ctx, t: &mut Ship, place: Place, rng: &mut ShipRng) {
    let extra = &c.v.w.rules.balance.catch_up;
    let rates = &c.v.w.rules.balance.npc_progress;
    if rng.unit() < rates.warrior_exp {
        c.plain_exp(extra.exp_base + i64::from(rng.0 % extra.exp_span));
    }
    let flag = t.ai.sub_kind == 1;
    if c.player.ai.rank > t.ai.rank
        && rng.unit() < rates.warrior_promote
        && (t.ai.rank < rates.limit || (flag && t.ai.rank < rates.flag_limit))
    {
        let pts = rng.int(rates.points_min, rates.points_max) as u32;
        coalition_points(&c.v.w.rules.balance.rank, t, pts);
        promote(&c.v.w.rules.balance.rank, t);
    }
    let rn = t.ai.rewards.len();
    if rng.unit() < rates.warrior_award
        && let Place::Planet(p) = place
        && (rn == 0 || rates.awards_per_rank * (usize::from(t.ai.rank) + 1) > rn)
    {
        award(c.v, t, p, &["ForAccomplishment", "ForSecretMission"], None);
    }
}

/// Доля силы корабля: сила / наибольшая сила рейнджеров в рейтинге.
pub(crate) fn strength_share(v: &View, s: &Ship) -> f64 {
    super::power::strength(v, s) / v.max_strength.max(1e-9)
}

fn remembered_strength_share(v: &View, s: &Ship) -> f64 {
    f64::from(v.w.ship_measures(s).strength_share)
}

/// Один проход `ShipImproveItems`: тяга `U` у **каждого** предмета списка первой (`n` тяг), самый
/// дорогой из прошедших `U < 0,5` (годен, корпус…орудие, надет или корпус, производитель 0…4 или 7, как у нового);
/// улучшение — крупное, если ТУ > 6, игрок есть, его доля силы > 0,6 и (своя < 0,5 или `U < 0,4`), иначе «любое»
/// `Si[0, 2](N · id)`; тяга `U < 0,3`
/// (только при выбранном) и без микромодуля — микромодуль на него же, иначе второй проход (снова `n` тяг; `U < 0,3`,
/// годен, надет, без микромодуля) и самому дорогому — микромодуль при `U < 0,9` (тяга — только если такой нашёлся).
/// `true` — микромодуль поставлен.
pub(crate) fn improve_pass(v: &View, s: &mut Ship, rng: &mut ShipRng) -> bool {
    let extra = &v.w.rules.balance.catch_up;
    let rates = &v.w.rules.balance.npc_progress;
    let tech = crate::shopdata::tech_level(v.w);
    let strong_player = tech > extra.strong_tech
        && crate::scripts::script_player(v.w)
            .and_then(|id| v.ship(id))
            .is_some_and(|p| remembered_strength_share(v, p) > extra.player_power);
    let weak = remembered_strength_share(v, s) < extra.own_power;
    let fit = |s: &Ship, i: &GearItem| {
        i.condition > 0.0
            && !i.broken
            && (i.installed || i.kind == crate::speed::HULL)
            && v.w.usable_by_tech(s, i)
    };
    let eq = &s.gear.equipment;
    let pass: Vec<bool> = eq.iter().map(|_| rng.unit() < rates.improve_pass).collect();
    // «Улучшаем» — показатели как у нового; орудия с ремонтом за узлы исключаются.
    let first = eq
        .iter()
        .enumerate()
        .filter(|(k, i)| {
            pass[*k]
                && fit(s, i)
                && (42..=67).contains(&i.kind)
                && (i.owner <= 4 || i.owner == 7)
                && !v.w.node_weapon(i)
                && v.w.as_new(i)
        })
        .max_by_key(|(k, i)| (i.price, std::cmp::Reverse(*k)))
        .map(|(k, _)| k);
    let immediate = first.filter(|&k| {
        let big = strong_player && (weak || rng.unit() < extra.big);
        // Иначе «любое» — малое, среднее или крупное по `Si[0, 2](N · id)` без тяги.
        let day = v.day();
        let it = &mut s.gear.equipment[k];
        let weapon = it.kind.saturating_sub(49);
        let any = day.wrapping_mul(it.id) % 3;
        super::buy::improve(v, it, weapon, if big { 2 } else { any });
        rng.unit() < extra.module && it.mm.is_none()
    });
    let target = immediate.or_else(|| {
        let eq = &s.gear.equipment;
        let pass: Vec<bool> = eq.iter().map(|_| rng.unit() < extra.module).collect();
        let second = eq
            .iter()
            .enumerate()
            .filter(|(j, i)| pass[*j] && fit(s, i) && i.mm.is_none())
            .max_by_key(|(j, i)| (i.price, std::cmp::Reverse(*j)))
            .map(|(j, _)| j);
        second.filter(|_| rng.unit() < extra.second)
    });
    match target {
        Some(j) => {
            let free = f64::from(super::items::free_space(s));
            random_module(v, s, j, free, rng)
        }
        None => false,
    }
}

/// Случайный микромодуль на предмет `k` корабля: до 51 попытки, пока не
/// принято 3. Попытка: окно приоритета `[п + 5·k, min(п + 40 + 20·k, 100)]`, `п = Round(remap(ТУ; 3 → 70, 7 → 0))`,
/// `k` — уже принято; генератор сдвигается тягой `I`, его новое состояние — зерно общего выбора микромодуля
/// «под предмет». Принят, если ставится,
/// прибавка веса
/// `(Size − 100) · вес / 100` (у корпуса — с минусом) меньше свободного места и не «дубль»: по каждому надетому
/// предмету с тем же модулем — тяга `I[0, 100]`, `> 65` — отказ. Ставится принятый с наибольшей выгодой (> 0,
/// [`super::buy::module_gain`]). `free` — свободное место для проверки: у лишнего орудия — корабля **без** него. `true` — поставлен. Раскладку после него делает вызывающий.
pub(crate) fn random_module(
    v: &View,
    s: &mut Ship,
    k: usize,
    free: f64,
    rng: &mut ShipRng,
) -> bool {
    let extra = &v.w.rules.balance.catch_up;
    let mods = &v.w.rules.shop.modules;
    let Some(it) = &s.gear.equipment.get(k).cloned() else {
        return false;
    };
    if mods.is_empty() {
        return false;
    }
    let fits = v.w.module_fitter(it);
    let (series, race) = (crate::combat::dom_series(s), s.race.clamp(0, 4) as u8);
    let tech = f64::from(crate::shopdata::tech_level(v.w));
    let p = crate::econ::remap(tech, extra.tech_low, extra.tech_high, extra.priority, 0.0)
        .round_ties_even() as i32;
    let sign = if it.kind == crate::speed::HULL {
        -1.0
    } else {
        1.0
    };
    let mut taken: Vec<usize> = Vec::new();
    for _ in 0..extra.attempts {
        if taken.len() >= extra.candidates {
            break;
        }
        let n = taken.len() as i32;
        let lo = (p + extra.low_step * n).min(100);
        let hi = (p + extra.width + extra.high_step * n).clamp(lo, 100);
        rng.int(0, 0);
        let Some(pos) = crate::shopdata::pick_module_for_item(
            &v.w.rules.balance.stock,
            mods,
            rng.0,
            (lo, hi),
            |m| crate::death::module_ok(m, series, race),
            &fits,
        )
        .filter(|&pos| fits(pos)) else {
            continue;
        };
        let m = &mods[pos];
        let gain = sign * f64::from(m.size - 100) * f64::from(it.size) / 100.0;
        if gain >= free {
            continue;
        }
        let index = pos as i32 + 1;
        let twins = s.gear.equipment.iter().filter(|i| {
            (i.installed || i.kind == crate::speed::HULL) && i.mm.is_some_and(|r| r.index == index)
        });
        let mut dup = false;
        for _ in twins {
            if rng.int(0, 100) > extra.repeat {
                dup = true;
                break;
            }
        }
        if !dup {
            taken.push(pos);
        }
    }
    let mut best: Option<(usize, GearItem, f64)> = None;
    for &pos in &taken {
        let mut with = s.gear.equipment[k].clone();
        super::buy::install(v, &mut with, pos, &mods[pos]);
        let g = super::buy::module_gain(v, s, k, &with).unwrap_or(0.0);
        if g > 0.0 && best.as_ref().is_none_or(|b| g > b.2) {
            best = Some((pos, with, g));
        }
    }
    match best {
        Some((_, with, _)) => {
            s.gear.equipment[k] = with;
            true
        }
        None => false,
    }
}

/// Улучшение снаряжения «невидимого прогресса»: после установки модуля — раскладка и сброс.
fn improve_once(c: &mut Ctx, t: &mut Ship, rng: &mut ShipRng) {
    if improve_pass(c.v, t, rng) {
        shed_after_module(c, t, rng);
    }
}

fn shed_after_module(c: &mut Ctx, t: &mut Ship, rng: &mut ShipRng) {
    if t.planet.is_some() || t.docked.is_some() {
        super::buy::arrange(c.v, t);
        let before = t.ai.money;
        let sales = t.ai.wear_log.sale_count();
        let trade = overload::sell_landed(c.v, t, c.trade.as_ref());
        // Код события 40 видит и доход этих суток, который копится в `c.money`.
        t.ai.wear_log.add_money(sales, c.money);
        if let Some(trade) = trade {
            t.ai.money = before;
            c.record_sale(t, trade);
        } else {
            c.money += i64::from(t.ai.money) - i64::from(before);
            t.ai.money = before;
        }
    } else if let Some(mut after) = arrange_after_module(c.v, t, rng, c.next_id) {
        if let Some(before) = c.overload.take() {
            after.after(before);
        }
        c.next_id = after.next_id;
        c.overload = Some(after);
    }
}

fn arrange_after_module(
    v: &View,
    t: &mut Ship,
    rng: &mut ShipRng,
    next_id: u32,
) -> Option<Overload> {
    super::buy::arrange(v, t);
    let after = overload::shed(v, t, rng, next_id)?;
    after.apply(t);
    Some(after)
}

/// Лишнее орудие: уровни `[Н, В]`, вид из «свободных» (1…12 и свои орудия модов) по текущему состоянию ГПСЧ, уровень и вес — тяги,
/// предмет — как предложение магазина, в трюм; улучшение `U < 0,5` (крупное — ТУ > 6, доля силы игрока > 0,6 и (своя <
/// 0,5 или `U < 0,4`)), микромодуль `U < 0,5`; раскладка.
fn extra_weapon(c: &mut Ctx, t: &mut Ship, rng: &mut ShipRng, player_share: f64, own_share: f64) {
    let id = c.next_id;
    c.next_id = c.next_id.wrapping_add(1);
    if build_extra_weapon(c.v, t, rng, player_share, own_share, id) {
        shed_after_module(c, t, rng);
    }
    optimize(c, t);
}

/// Общее создание орудия. Итог `true` означает, что после вживления надо сбросить перегруз.
pub(super) fn build_extra_weapon(
    v: &View,
    t: &mut Ship,
    rng: &mut ShipRng,
    player_share: f64,
    own_share: f64,
    id: u32,
) -> bool {
    let tu = crate::shopdata::tech_level(v.w);
    let hi = if rng.unit() < v.w.rules.balance.catch_up.advanced {
        tu + 1
    } else {
        tu
    }
    .clamp(v.w.rules.balance.catch_up.min_level, 8);
    let lo =
        (hi - v.w.rules.balance.catch_up.spread).clamp(1, v.w.rules.balance.catch_up.min_level);
    let k =
        v.w.weapon_pool()
            .pick(crate::custom_weapons::FREE, lo, hi, rng.0);
    let level = rng.int(lo, hi);
    let base = v.w.weapon_avg_size(k);
    let size = rng.int(
        (base * v.w.rules.balance.catch_up.mass).round_ties_even() as i32,
        base.round_ties_even() as i32,
    );
    let owner = t.owner.clamp(0, 7) as u8;
    let mut it =
        v.w.new_gear(super::shop::OFFER_WEAPON, k, level, size, owner, id);
    it.condition = 100.0;
    it.installed = false;
    if rng.unit() < v.w.rules.balance.catch_up.enhance {
        let big = tu > v.w.rules.balance.catch_up.strong_tech
            && player_share > v.w.rules.balance.catch_up.player_power
            && (own_share < v.w.rules.balance.catch_up.own_power
                || rng.unit() < v.w.rules.balance.catch_up.big);
        if big {
            super::buy::improve(v, &mut it, k, 2);
        } else {
            super::buy::improve_any(v, &mut it, k);
        }
    }
    let free = f64::from(super::items::free_space(t));
    t.gear.equipment.push(it);
    let k = t.gear.equipment.len() - 1;
    rng.unit() < v.w.rules.balance.catch_up.install && random_module(v, t, k, free, rng)
}

/// Раскладка и оптимизация трюма после лишнего орудия: продажа лишнего
/// снаряжения, снятого и товаров при оставшемся перегрузе. В космосе — то же: предметы — за остаточную цену, товары — по средней стоимости груза, выброса и тяг нет.
fn optimize(c: &mut Ctx, t: &mut Ship) {
    let v = c.v;
    c.optimized = true;
    super::buy::arrange(v, t);
    let before = t.ai.money;
    let sales = t.ai.wear_log.sale_count();
    sell_excess_equipment(v, t);
    t.ai.wear_log.add_money(sales, c.money);
    c.money += i64::from(t.ai.money) - i64::from(before);
    t.ai.money = before;
    if t.planet.is_none() && t.docked.is_none() {
        let Some(sale) = super::trade::sell_overload(v, t, None, None) else {
            return;
        };
        c.money += i64::from(sale.money) - i64::from(before);
        t.ai.cargo = sale.cargo;
        t.gear.cargo = sale.weight;
        // Трюм в итог суток уносит запись сброса; снаряжение в неё ставит [`run`].
        let o = c.overload.get_or_insert_with(|| Overload {
            dropped: t.ai.dropped.clone(),
            star: t.star,
            next_id: c.next_id,
            ..Default::default()
        });
        (o.cargo, o.weight) = (sale.cargo, sale.weight);
        return;
    }
    if let Some(after) = overload::sell_remaining_goods(v, t, c.trade.as_ref()) {
        c.record_sale(t, after);
    }
}

pub(super) fn sell_excess_equipment(v: &View, ship: &mut Ship) {
    super::buy::shed_excess(v, ship);
    super::stay::surrender_removed(v, ship);
    super::stay::sell_removed(v, ship);
}
