use crate::ai::{
    Act, Patch, buy, dominator, enemy, extort, help, items, military, power, queue::Goal,
    rng::ShipRng, tree::Tree, view::*,
};
use crate::model::*;
use crate::speed::HULL;

/// Возвращает признак немедленного назначения целей на охраняемый корабль.
fn pick(v: &View, s: &Ship, rng: &mut ShipRng, tree: &mut Tree, patch: &mut Patch) -> bool {
    let kind = kind_of(s);
    let clan = kind == 3 && s.look.pirate_kind != 0;
    match kind {
        5..=13 => patch.enemy = Some(0),
        2 => patch.enemy = enemy::trader_pick(v, s),
        0 => {
            let series = s.look.dominator.unwrap_or((1, 0)).1;
            if !dominator::enemy_valid(v, s, series) && v.armed(s) {
                patch.enemy =
                    Some(dominator::pick_enemy(v, s, series, rng, &mut patch.reveals).unwrap_or(0));
            }
        }
        4 if !military::afraid(v, s) && v.armed(s) && !enemy::enemy_ok(v, s, true) => {
            patch.enemy = enemy::military_pick(v, s, military::group_of(v, s.id).is_some());
        }
        1 | 3 if v.armed(s) && !enemy::enemy_ok(v, s, clan) => {
            if clan {
                patch.enemy = Some(enemy::clan_pick(v, s, rng).unwrap_or(0));
                return false;
            }
            // Хватает надетого крюка, исправность и техника не смотрятся.
            if kind == 3 && !v.hook_on(s) {
                return false;
            }
            if kind == 1
                && s.ai.partner != 0
                && let Some(p) = v.ship(s.ai.partner)
                && p.star == s.star
                && p.ai.enemy != 0
                && let Some(e) = v.ship(p.ai.enemy)
                && ((p.order.kind == OrderKind::Follow && p.order.obj == e.id)
                    || (e.order.kind == OrderKind::Follow && e.order.obj == p.id))
                && !(crate::ship_talk::female(s) && crate::ship_talk::female(e))
                && e.star == s.star
                && e.id != s.id
                && v.in_space(e)
            {
                patch.enemy = Some(e.id);
                return false;
            }
            if (kind == 3 || s.ai.preference == 1)
                && let Some(g) = enemy::guarded_prey(v, s)
            {
                patch.enemy = Some(g);
                return kind == 3;
            }
            let quick;
            (patch.enemy, quick) = if kind == 1 {
                (enemy::ranger_pick(v, s, rng), false)
            } else {
                enemy::independent_pick(v, s, rng)
            };
            // Ранний выход упрощённой ветви независимого пирата — без вымогательства.
            if !quick
                && let Some(t) = patch.enemy.and_then(|id| v.ship(id))
                && extort::at_pick(t)
                && let Some(x) = extort::attempt(v, s, t, rng, extort::next_id(v, patch))
            {
                if x.paid {
                    extort::settle(s, &tree.cur, &x, patch);
                    // Враг := прежний; полёт к цели — только за груз.
                    if s.ai.enemy != t.id {
                        patch.enemy = Some(s.ai.enemy);
                    }
                    x.move_extorter(tree);
                }
                patch.extortions.push(x);
            }
        }
        _ => {}
    }
    false
}

fn engage(v: &View, s: &Ship, rng: &mut ShipRng, tree: &mut Tree, patch: &mut Patch) {
    let kind = kind_of(s);
    if kind == 4
        && let Some(goal) = military::combat_maneuver(v, s, rng, patch)
    {
        tree.set(goal, false);
        return;
    }
    let target = (s.ai.enemy != 0).then_some(s.ai.enemy);
    let limit = match kind {
        1 => v.w.rules.balance.scenarios.mode_one,
        3 => v.w.rules.balance.scenarios.mode_three,
        4 => v.w.rules.balance.scenarios.mode_four,
        0 | 2 => {
            if tree.kind() == OrderKind::Follow {
                tree.clear();
            }
            let Some(e) = target
                .and_then(|id| v.ship(id))
                .filter(|e| e.star == s.star && !e.hyper && e.id != s.id)
            else {
                return;
            };
            if v.in_space(e) {
                if kind == 0
                    || v.w
                        .stars
                        .get(&s.star)
                        .is_none_or(|st| st.ai.control[0] != SIDE_PIRATES || st.ai.battle)
                {
                    tree.set(Goal::Follow(e.id, 1), false);
                }
                if kind == 2 && power::chance(v, s, e) < v.w.rules.balance.scenarios.flee {
                    // Транспорт не меняет своё зерно при входе в бой.
                    let mut local = ShipRng(s.ai.rng);
                    let got = help::ask(v, s, e, &mut local, patch);
                    if !got.is_empty() {
                        patch.helpers = got;
                        tree.set(Goal::Follow(e.id, 1), true);
                    }
                }
            } else if kind == 0
                && let Some(p) = e.planet.and_then(|id| v.w.planets.get(&id))
            {
                // К пристыкованному врагу доминатор не летит.
                tree.set(Goal::Fly(p.pos_at(0.0)), false);
            }
            return;
        }
        _ => return,
    };
    enemy::pursue(v, s, tree, patch, rng, target, limit);
}

impl World {
    /// Выбор врага (`select`) или бой корабля `id` вне его суток — в «свободном выходе» скрипта и при плохом расставании с
    /// напарником. Возвращает согласившихся на просьбу о помощи.
    pub(crate) fn free_flight_combat(&mut self, id: ShipId, select: bool) -> Vec<ShipId> {
        let v = View::new(self);
        let s = &self.ships[&id];
        let star = s.star;
        let mut tree = Tree::new(s);
        let mut patch = Patch::default();
        let mut rng = ShipRng(s.ai.rng);
        let aim = if select {
            pick(&v, s, &mut rng, &mut tree, &mut patch)
        } else {
            engage(&v, s, &mut rng, &mut tree, &mut patch);
            false
        };
        let s = self.ships.get_mut(&id).unwrap();
        s.ai.rng = rng.0;
        if let Some(e) = patch.enemy {
            s.ai.enemy = e;
        }
        if let Some(m) = patch.money {
            s.ai.money = m;
        }
        // «Перемирие» до согласия: под ним вылетает отданный груз.
        let mut truce = s.ai.truce;
        if let Some(t) = patch.truce {
            s.ai.truce = t;
        }
        // Давление набега — до записи вымогательства: его перемирие уже в патче.
        if let Some(p) = patch.pressure {
            s.ai.pressure = p;
        }
        if let Some(nodes) = patch.flag_nodes {
            military::apply_flag_nodes_with(&self.rules.balance.decay, s, &nodes);
        }
        if patch.refresh {
            crate::ship_talk::recalc_speed(s);
        }
        if let Some(aims) = &patch.aims {
            crate::targets::set_aims(s, aims);
        }
        let (act, absolute) = tree.finish();
        // Под замком скрипта решение идёт, а приказ не ставится.
        if !matches!(act, Act::Keep) && s.ai.script_absolute == 0 {
            s.ai.absolute = absolute;
            self.give_order(
                id,
                match act {
                    Act::Set(g) => g.order(),
                    _ => Order::none(),
                },
            );
        }
        // Союзник согласился помочь кораблю игрока: «атака с преследованием» вместо следования.
        if let Some(t) = patch.pursuit {
            self.follow_targets.insert(id, t);
        }
        if patch.refresh {
            self.refresh_ship_measures(id);
        }
        for x in patch.extortions {
            self.apply_extortion_outside_day(&x, Some(truce));
            if x.paid {
                truce = x.target;
            }
        }
        for (p, c) in patch.reveals {
            self.reveal_series(p, c);
        }
        // Активность карьер за просьбу о помощи.
        if let Some(s) = self.ships.get_mut(&id) {
            for (k, n) in patch.activity.iter().enumerate().filter(|(_, n)| **n > 0) {
                crate::rank::add_activity(s, k, *n);
            }
        }
        let helpers = patch.helpers.iter().map(|h| h.ship).collect();
        for h in patch.helpers {
            self.help_guns(h);
            if let Some(other) = self.ships.get_mut(&h.ship)
                && let Some(order) = help::accept(other, h.target)
            {
                self.give_order(h.ship, order);
            }
        }
        self.add_hails(&patch.hails);
        for (t, _) in patch.slights {
            self.slight(t, id);
        }
        for c in patch.chats {
            self.chat_ether(&c);
        }
        if aim {
            self.assign_targets_where(star, false, |_, s| s.id == id);
        }
        helpers
    }

    pub(crate) fn best_cargo_module(&self, s: &Ship) -> Option<(usize, usize, GearItem)> {
        let v = View::new(self);
        let free = i64::from(items::free_space(s)) + 1;
        for (mi, m) in s.gear.equipment.iter().enumerate() {
            if m.installed || m.kind != crate::shipcmd::implant::MODULE {
                continue;
            }
            let Some(pos) =
                m.mm.and_then(|r| usize::try_from(r.index.checked_sub(1)?).ok())
            else {
                continue;
            };
            let Some(t) = self.rules.shop.modules.get(pos) else {
                continue;
            };
            for worn in [true, false] {
                let mut best = None;
                let mut gain = 0.0;
                for (k, it) in s.gear.equipment.iter().enumerate() {
                    if (it.installed || it.kind == HULL) != worn || !self.module_fits(m, it) {
                        continue;
                    }
                    let change = i64::from(it.size) * (i64::from(t.size) - 100);
                    let delta = if it.kind == HULL { -change } else { change };
                    if delta > free * 100 {
                        continue;
                    }
                    let mut with = it.clone();
                    buy::install(&v, &mut with, pos, t);
                    if with.kind == HULL {
                        with.hp = with.hp.min(with.size);
                    }
                    if let Some(g) = buy::module_gain(&v, s, k, &with)
                        && g > gain
                    {
                        gain = g;
                        best = Some((mi, k, with));
                    }
                }
                if best.is_some() {
                    return best;
                }
            }
        }
        None
    }

    pub(super) fn free_flight_modules(&mut self, id: ShipId) {
        while let Some((mi, k, item)) = self.ships.get(&id).and_then(|s| self.best_cargo_module(s))
        {
            let s = self.ships.get_mut(&id).unwrap();
            s.gear.equipment[k] = item;
            let used = s.gear.equipment.remove(mi);
            self.refresh(id);
            self.destroyed_gear(&used);
        }
    }
}
