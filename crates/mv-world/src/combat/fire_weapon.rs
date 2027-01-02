//! Немедленный выстрел из кода действия.
use super::*;
use std::mem::{swap, take};

/// На время скрипта корабли, астероиды, снаряды и генераторы доступны через мир
/// (with_world_updates). Остаток состояния шага нужен при повторном входе из FireWeapon.
/// В частности нельзя второй раз применять награды, начинать плёнку заново или терять
/// уже сбитые снаряды. Переносим списки без копирования.
#[derive(Clone, Debug, Default)]
pub(crate) struct FireFrame {
    star: StarId,
    k: usize,
    steps: usize,
    between_player_days: bool,
    /// Сделанные проходы разлёта ([`Fight::passes`]).
    passes: usize,
    out: CombatDay,
    dead: BTreeMap<ShipId, usize>,
    falling: Vec<ShipId>,
    gone: Vec<u32>,
    marked: Vec<u32>,
    flights: Vec<crate::missiles::Flight>,
    planned: BTreeMap<(ShipId, u32), (u8, u32)>,
    items: Vec<(f64, f64)>,
    node_flights: Vec<(usize, Option<usize>)>,
    replan: BTreeMap<ShipId, Plan>,
    /// Путь кораблей с этого шага: для старта снаряда, пущенного кодом (`LaunchMissile`).
    ways: BTreeMap<ShipId, Way>,
    /// Разбитые этим кодом ([`World::forget_broken`]).
    forget: Vec<ShipId>,
}

/// Путь корабля суток с идущего шага: курс, последний узел, если узлы ещё остались, остаток от следующего узла и ушёл ли
/// корабль со сцены — сел, пристыковался, улетел в гипер или в дыру.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Way {
    pub(crate) heading: f64,
    pub(crate) last: Option<(f64, f64)>,
    pub(crate) rest: f64,
    pub(crate) away: bool,
}

impl FireFrame {
    fn exchange(&mut self, f: &mut Fight<'_>) {
        swap(&mut self.out, &mut f.out);
        swap(&mut self.dead, &mut f.dead);
        swap(&mut self.falling, &mut f.falling);
        swap(&mut self.gone, &mut f.gone);
        swap(&mut self.marked, &mut f.marked);
        swap(&mut self.flights, &mut f.flights);
        swap(&mut self.planned, &mut f.planned);
        swap(&mut self.items, &mut f.items);
        swap(&mut self.node_flights, &mut f.node_flights);
    }
}

impl Fight<'_> {
    pub(crate) fn with_fire_frame<R>(&mut self, run: impl FnOnce(&mut World) -> R) -> R {
        let mut frame = Box::new(FireFrame {
            star: self.star,
            k: self.step.get(),
            steps: self.steps,
            between_player_days: self.between_player_days,
            passes: self.passes.get(),
            ways: self.ways_now(),
            ..Default::default()
        });
        frame.exchange(self);
        let prev = self.w.fire_frame.replace(frame);
        let r = run(self.w);
        let mut frame = std::mem::replace(&mut self.w.fire_frame, prev).expect("кадр боя");
        frame.exchange(self);
        for (id, plan) in std::mem::take(&mut frame.replan) {
            if !self.work.contains_key(&id)
                && let Some(s) = self.w.ships.get(&id)
            {
                self.work.insert(id, s.clone());
                self.order.push(id);
            }
            self.hooks.out.idle_at.remove(&id);
            self.hooks.out.idle.remove(&id);
            self.moved.remove(&id);
            self.plans.to_mut().insert(id, plan.clone());
            self.out.reconnected.insert(id, plan);
        }
        self.forgotten.append(&mut frame.forget);
        r
    }

    /// Уже летящие снаряды сохраняют путь и признак гибели. Только что созданные начинают путь на кадре скрипта.
    pub(crate) fn read_script_missiles(&mut self, seen: Vec<crate::missile::Missile>, frame: u16) {
        for m in seen {
            if let Some(f) = self.flights.iter_mut().find(|f| f.m.id == m.id) {
                f.m = m;
            } else {
                self.flights.push(crate::missiles::Flight::new(m, frame));
            }
        }
    }
}

impl World {
    /// `HullHP` разбил корабль `id`: посреди суток его звезды, пишущей плёнку, ссылки
    /// на него снимаются, как при гибели; в прочих случаях остаются до удаления корабля.
    pub(crate) fn forget_broken(&mut self, id: ShipId) {
        let Some(star) = self.ships.get(&id).map(|s| s.star) else {
            return;
        };
        if self.filming == Some((star, true))
            && let Some(f) = self.fire_frame.as_mut().filter(|f| f.star == star)
        {
            f.forget.push(id);
        }
    }

    /// Корабль `id` раньше в эти же сутки звезды `star` сел или ушёл: в мире он до конца её суток ещё «в космосе».
    pub(crate) fn off_stage(&self, star: StarId, id: ShipId) -> bool {
        (self.fire_frame.as_ref())
            .is_some_and(|a| a.star == star && a.ways.get(&id).is_some_and(|w| w.away))
    }

    pub(crate) fn item_gone_in_battle(&self, z: StarId, id: u32) -> bool {
        self.fire_frame
            .as_ref()
            .is_some_and(|a| a.star == z && a.gone.contains(&id))
    }

    pub(crate) fn detach_battle_item(&mut self, z: StarId, id: u32) {
        if let Some(a) = self.fire_frame.as_mut().filter(|a| a.star == z) {
            a.gone.push(id);
            for t in a.planned.values_mut().filter(|t| **t == (TARGET_ITEM, id)) {
                *t = (0, 0);
            }
        }
    }

    /// Новый путь нужен уже в следующей фазе этого шага. Генераторы и бой заново не запускаются.
    pub(crate) fn connect_ship(&mut self, id: ShipId) -> Result<(), String> {
        let s = self
            .ships
            .get(&id)
            .filter(|_| id != 0)
            .ok_or("Error.Script ShipConnect ship=nil")?;
        let z = s.star;
        if z == 0 || !self.stars.contains_key(&z) {
            return Err("Error.Script ShipConnect ship.FCurStar=nil".into());
        }
        // ShipVisibility сразу после подключения (ExpTC) заменяет проявление.
        self.ships.get_mut(&id).unwrap().ai.script_visibility = None;
        if let Some(f) = self.fire_frame.as_ref().filter(|a| a.star == z) {
            let k = f.k.min(f.steps);
            let steps = f.steps;
            let plan = self.connect_plan(z, id, k, steps);
            self.ai.script_paths.insert(id, plan.nodes.clone());
            self.fire_frame.as_mut().unwrap().replan.insert(id, plan);
            self.connections
                .insert((z, id), crate::sim::frame_of(k, steps));
            self.ships.get_mut(&id).unwrap().look.alpha = if k + 1 >= steps { 255 } else { 0 };
        } else if let Some((star, frame)) = self.film_step
            && star == z
        {
            // На OnStep(0) план ещё будет построен для всей звезды. В хвосте хода движения уже нет.
            self.connections.insert((z, id), frame);
            self.ships.get_mut(&id).unwrap().look.alpha = if frame == 0 { 0 } else { 255 };
        }
        Ok(())
    }

    pub(crate) fn fire_weapon(&mut self, ship: ShipId, target: (u8, u32), gun: GearItem) {
        let Some(from) = self.ships.get(&ship) else {
            return;
        };
        let star = from.star;
        if !self.stars.contains_key(&star) {
            return;
        }
        if target.0 == TARGET_SHIP
            && self
                .ships
                .get(&target.1)
                .and_then(crate::targets::hull_hp)
                .unwrap_or(0)
                <= 0
        {
            return;
        }
        let range = if gun.id == 0 {
            0.
        } else {
            self.weapon_range(from, &gun)
        };
        let aim = (target.0 == TARGET_SHIP).then_some(target.1);
        self.script_fight(star, [Some(ship), aim], |f, k| {
            let weapon = gun.id;
            f.script_gun = Some(gun);
            f.shoot(
                &Ev {
                    ship,
                    weapon,
                    slot: 0,
                    step: k,
                },
                k,
                target,
                range,
            );
        });
    }

    /// `WeaponHit`: одно попадание орудия `gun` без выстрела. По кораблю — итог отнятый урон, со
    /// знаком минус — поглощённый щитами; по снаряду — 1 сбит, 0 нет; иная цель — `None`.
    pub(crate) fn weapon_hit(
        &mut self,
        ship: ShipId,
        target: (u8, u32),
        gun: GearItem,
        direct: bool,
    ) -> Option<i32> {
        let star = self.ships.get(&ship)?.star;
        if !self.stars.contains_key(&star) {
            return None;
        }
        match target.0 {
            // Прочность цели не проверяется: разбитый гибнет ещё раз.
            TARGET_SHIP => Some(
                self.script_fight(star, [Some(ship), Some(target.1)], |f, k| {
                    f.script_strike(ship, target.1, &gun, direct, k)
                }),
            ),
            TARGET_MISSILE => Some(self.script_fight(star, [Some(ship), None], |f, k| {
                i32::from(f.hit_down(ship, gun.id, target.1, k))
            })),
            _ => None,
        }
    }

    /// `LaunchMissile`: один снаряд орудия `gun` от корабля; `shot` — номер выстрела веера.
    /// Итог — номер снаряда.
    pub(crate) fn launch_missile(
        &mut self,
        ship: ShipId,
        target: (u8, u32),
        gun: &GearItem,
        shot: usize,
    ) -> Option<u32> {
        let star = self.ships.get(&ship)?.star;
        if !self.stars.contains_key(&star) {
            return None;
        }
        // Посреди шагов звезды старт сразу, вне их — при подготовке шагов.
        let now = self.fire_frame.as_ref().is_some_and(|a| a.star == star);
        Some(self.script_fight(star, [Some(ship), None], |f, k| {
            f.script_launch(ship, target, gun, shot, k, now)
        }))
    }

    /// Исполнить `run` над боем звезды `star`: посреди её суток — над идущим боем (кадр [`FireFrame`]), иначе — над
    /// отдельным, итог которого применяется сразу. `extra` — корабли, которые нужны в бою, даже если отбор плана их не
    /// берёт.
    pub(crate) fn script_fight<R>(
        &mut self,
        star: StarId,
        extra: [Option<ShipId>; 2],
        run: impl FnOnce(&mut Fight<'_>, usize) -> R,
    ) -> R {
        let mut frame = if self.fire_frame.as_ref().is_some_and(|a| a.star == star) {
            self.fire_frame.take()
        } else {
            None
        };
        // Вне суток звезды проходов разлёта нет: выпавшее ждёт её следующих суток ([`World::launch_drops`]).
        let (k, steps, passes) = (frame.as_ref()).map_or((0, 1, 1), |a| (a.k, a.steps, a.passes));
        let ids = self.ships.in_star(star).map(|s| s.id).collect::<Vec<_>>();
        let plans = BTreeMap::new();
        let mut f = Fight::new(self, star, &ids, &plans, steps);
        f.between_player_days = frame.as_ref().map_or_else(
            || f.w.ships.in_star(star).any(|s| f.w.is_player_ship(s)),
            |a| a.between_player_days,
        );
        // Ссылки скрипта не проходят отбор плана (в том числе по звезде и посадке).
        for id in extra.into_iter().flatten() {
            if let std::collections::btree_map::Entry::Vacant(e) = f.work.entry(id)
                && let Some(s) = f.w.ships.get(&id)
            {
                e.insert(s.clone());
            }
        }
        if let Some(a) = frame.as_mut() {
            let seen = take(&mut f.flights);
            a.exchange(&mut f);
            f.ways = take(&mut a.ways);
            f.out.next_item = f.w.ai.next_item_id;
            f.out.galaxy_rng = f.w.ai.rng;
            let tick = f.w.film_step.map_or(0, |(_, v)| v);
            f.read_script_missiles(seen.into_iter().map(|t| t.m).collect(), tick);
        }
        f.step.set(k);
        f.passes.set(passes);
        let r = run(&mut f, k);
        if let Some(mut a) = frame {
            // Наружный бой применит общий итог в конце суток. Следующая команда
            // этого же скрипта должна сразу видеть результат выстрела.
            for (id, s) in take(&mut f.work) {
                if let Some(dst) = f.w.ships.get_mut(&id) {
                    *dst = s;
                }
            }
            f.w.ai.next_item_id = f.out.next_item;
            f.w.ai.rng = f.out.galaxy_rng;
            f.w.ai.next_missile = f.next_missile;
            if let Some(st) = f.w.stars.get_mut(&star) {
                st.rng = f.rocks.rng.0;
                st.asteroids = take(&mut f.rocks.list);
                // Сбитый этим же кодом снаряд для него уже исчез.
                st.missiles = (f.flights.iter().filter(|t| !t.gone))
                    .map(|t| t.m.clone())
                    .collect();
            }
            a.exchange(&mut f);
            a.ways = take(&mut f.ways);
            f.w.fire_frame = Some(a);
        } else {
            // Вне боя отмеченные взрывом соседи ждут ближайших суток звезды.
            f.mark_items();
            let Fight {
                work,
                mut out,
                rocks,
                flights,
                next_missile,
                ..
            } = f;
            out.ships = work;
            let dead: Vec<_> = out.dead.iter().map(|d| d.0).collect();
            (out.missiles, out.missile_tracks) =
                crate::missiles::finish(flights, &dead, |m| self.missile_track(m));
            out.next_missile = next_missile;
            out.rocks = Some((rocks.list, rocks.rng.0));
            // Выпавшее вне суток звезды летит её следующие сутки.
            let drops = take(&mut out.drops);
            self.launch_drops(star, drops);
            // Убитые остаются в списке звезды разбитыми: убирает их конец её суток, до него корабль может поднять ремонт.
            self.apply_combat(star, &out, |_| 0, &mut Vec::new(), &mut []);
        }
        r
    }
}
