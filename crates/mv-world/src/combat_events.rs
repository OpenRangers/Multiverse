//! События кодов действий посреди боя.
//!
//! Бой звезды считается на копиях кораблей ([`Fight`]), а код скрипта работает с миром. На время кода копии боя
//! меняются местами с кораблями мира: код видит состояние боя (прочность, износ, состояния), положения кораблей на
//! идущем шаге и снаряды в полёте; счётчики номеров предметов и снарядов и ГПСЧ галактики — те, что у боя. После кода
//! копии возвращаются в бой вместе с правками кода, а корабли мира — прежние.
//!
//! Правки кода вне полей боя (деньги, трюм, сведения, отношения…) — разность слепков корабля до и после кода — копятся
//! в итоге боя и при его применении ложатся на корабли мира до полей боя ([`apply_patches`]): поля боя затем берутся из
//! копий, как без скриптов. Списки с номерами (`id`: снаряжение, артефакты, сведения) сводятся по номеру, прочие — по
//! месту.
//!
//! Решения движка: предметы в космосе код видит и меняет в мире напрямую (бой держит свою копию их точек и убирает
//! уничтоженные при применении); правки кода в снарядах возвращаются в бой ([`Fight::read_script_missiles`]). Без кодов
//! действий в мире ничего этого нет — бой идёт как без скриптов.

use crate::ai::rng::ShipRng;
use crate::combat::{
    Fight, Marks, T_ACID, T_BLOCK_D, T_BLOCK_W, T_DROP_CARGO, T_MAGNET, T_MORE_DROP, T_SHOCK,
};
use crate::model::*;
use crate::scripts::events::{Fire, ON_REDUCE_EQ_BATTLE, REF_ASTEROID, REF_MISSILE};
use crate::scripts::{REF_ITEM, REF_SHIP, REF_STAR};
use crate::stock_guns::StockGuns;
use mv_script::Value;
use serde_json::Value as J;
use std::collections::BTreeMap;

/// Метки попадания: бит `n` — метка `n` по [`MARK_NAMES`].
pub(crate) mod mark {
    pub const ENERGY: u32 = 1 << 0;
    pub const SPLINTER: u32 = 1 << 1;
    pub const MISSILE: u32 = 1 << 2;
    pub const DECELERATE: u32 = 1 << 3;
    pub const DESTRUCT: u32 = 1 << 4;
    pub const DRAIN: u32 = 1 << 5;
    pub const SHOCK: u32 = 1 << 6;
    pub const ACID: u32 = 1 << 7;
    pub const MAGNETIC: u32 = 1 << 8;
    pub const DECELERATE_A: u32 = 1 << 9;
    pub const DECELERATE_AEX: u32 = 1 << 10;
    pub const UNDEFENDABLE: u32 = 1 << 11;
    pub const NON_LETHAL: u32 = 1 << 12;
    pub const MORE_DROP: u32 = 1 << 15;
    pub const DROP_CARGO: u32 = 1 << 16;
    pub const REDUCE_ENGINE: u32 = 1 << 17;
    pub const BLOCK_WEAPON: u32 = 1 << 18;
    pub const BLOCK_DROID: u32 = 1 << 19;
    pub const NO_DELTA: u32 = 1 << 20;
    /// Сканерные метки: `ScanBonus` … `BlockDroid`.
    pub const SCAN: u32 = 0x7F << 13;
}

/// Имена меток по битам — как в `WeaponMods` и данных орудий.
pub(crate) const MARK_NAMES: [&str; 21] = [
    "Energy",
    "Splinter",
    "Missile",
    "Decelerate",
    "Destruct",
    "Drain",
    "Shock",
    "Acid",
    "Magnetic",
    "DecelerateA",
    "DecelerateAEx",
    "Undefendable",
    "NonLethal",
    "ScanBonus",
    "BonusToDamaged",
    "MoreDrop",
    "DropCargo",
    "ReduceEngine",
    "BlockWeapon",
    "BlockDroid",
    "NoDelta",
];

pub(crate) fn weapon_marks(guns: &StockGuns, kind: u8, mods: &str) -> u32 {
    let mut m = guns.marks(kind);
    for t in mods.split(|c: char| !c.is_alphanumeric()) {
        if let Some(i) = MARK_NAMES.iter().position(|n| *n == t) {
            m |= 1 << i;
        }
    }
    m
}

impl Marks {
    pub(crate) fn of_bits(bits: u32, scan: bool, engine: bool, raw: i32, missile: u32) -> Self {
        let slows = [mark::DECELERATE, mark::DECELERATE_A, mark::DECELERATE_AEX]
            .iter()
            .filter(|b| bits & **b != 0)
            .count() as i32;
        let mut tags = 0;
        for (b, t) in [
            (mark::SHOCK, T_SHOCK),
            (mark::ACID, T_ACID),
            (mark::MAGNETIC, T_MAGNET),
            (mark::BLOCK_WEAPON, T_BLOCK_W),
            (mark::BLOCK_DROID, T_BLOCK_D),
            (mark::DROP_CARGO, T_DROP_CARGO),
            (mark::MORE_DROP, T_MORE_DROP),
        ] {
            if bits & b != 0 {
                tags |= t;
            }
        }
        Self {
            slows,
            reduce: scan && engine && bits & mark::REDUCE_ENGINE != 0,
            scan,
            tags,
            raw,
            bits,
            missile,
        }
    }
}

/// Ссылки скрипта на объекты боя; номер 0 — «нет объекта».
pub(crate) fn sref(id: ShipId) -> Value {
    Value::Dword(if id == 0 { 0 } else { REF_SHIP | id })
}

pub(crate) fn iref(id: u32) -> Value {
    Value::Dword(REF_ITEM | id)
}

pub(crate) fn mref(id: u32) -> Value {
    Value::Dword(REF_MISSILE | id)
}

pub(crate) fn aref(id: u32) -> Value {
    Value::Dword(REF_ASTEROID | id)
}

pub(crate) fn star_ref(id: StarId) -> Value {
    Value::Dword(REF_STAR | id)
}

pub(crate) fn none() -> Value {
    Value::Dword(0)
}

/// Шаг пути в слепке корабля.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Key(String),
    Index(usize),
    /// Элемент списка с полем `id`.
    Id(u64),
}

/// Правка слепка.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Set(J),
    Remove,
    /// Новый элемент списка с номерами — в конец.
    Push(J),
    /// Порядок списка с номерами: код его поменял.
    Order(Vec<u64>),
}

pub type Patch = (Vec<Seg>, Op);

/// Номера элементов списка, если у всех есть ненулевое неповторяющееся поле `id`.
fn ids(v: &[J]) -> Option<BTreeMap<u64, &J>> {
    let mut m = BTreeMap::new();
    for e in v {
        let id = e.get("id")?.as_u64().filter(|x| *x != 0)?;
        if m.insert(id, e).is_some() {
            return None;
        }
    }
    Some(m)
}

fn id_of(e: &J) -> Option<u64> {
    e.get("id")?.as_u64()
}

/// Разность слепков `a` → `b`.
pub fn diff(a: &J, b: &J, path: &mut Vec<Seg>, out: &mut Vec<Patch>) {
    match (a, b) {
        (J::Object(x), J::Object(y)) => {
            for (k, vb) in y {
                path.push(Seg::Key(k.clone()));
                match x.get(k) {
                    Some(va) => diff(va, vb, path, out),
                    None => out.push((path.clone(), Op::Set(vb.clone()))),
                }
                path.pop();
            }
            for k in x.keys().filter(|k| !y.contains_key(*k)) {
                let mut p = path.clone();
                p.push(Seg::Key(k.clone()));
                out.push((p, Op::Remove));
            }
        }
        (J::Array(x), J::Array(y)) => {
            if let (Some(ix), Some(iy)) = (ids(x), ids(y)) {
                for (id, vb) in &iy {
                    match ix.get(id) {
                        Some(va) => {
                            path.push(Seg::Id(*id));
                            diff(va, vb, path, out);
                            path.pop();
                        }
                        None => out.push((path.clone(), Op::Push((*vb).clone()))),
                    }
                }
                for id in ix.keys().filter(|id| !iy.contains_key(id)) {
                    let mut p = path.clone();
                    p.push(Seg::Id(*id));
                    out.push((p, Op::Remove));
                }
                let left = x.iter().filter_map(id_of).filter(|id| iy.contains_key(id));
                let now = y.iter().filter_map(id_of);
                // Push выше идёт по номерам. Вставка внутрь списка или несколько
                // новых предметов в ином порядке тоже требуют перестановки.
                let added = iy.keys().filter(|id| !ix.contains_key(id)).copied();
                if !left.chain(added).eq(now.clone()) {
                    out.push((path.clone(), Op::Order(now.collect())));
                }
            } else if x.len() == y.len() {
                for (i, (va, vb)) in x.iter().zip(y).enumerate() {
                    path.push(Seg::Index(i));
                    diff(va, vb, path, out);
                    path.pop();
                }
            } else {
                out.push((path.clone(), Op::Set(b.clone())));
            }
        }
        _ if a != b => out.push((path.clone(), Op::Set(b.clone()))),
        _ => {}
    }
}

fn walk<'a>(mut j: &'a mut J, path: &[Seg]) -> Option<&'a mut J> {
    for s in path {
        j = match (s, j) {
            (Seg::Key(k), J::Object(m)) => m.get_mut(k)?,
            (Seg::Index(i), J::Array(a)) => a.get_mut(*i)?,
            (Seg::Id(id), J::Array(a)) => a.iter_mut().find(|e| id_of(e) == Some(*id))?,
            _ => return None,
        };
    }
    Some(j)
}

/// Наложить правку; путь, которого в слепке нет, пропускается.
pub fn apply(root: &mut J, (path, op): &Patch) {
    if let Op::Push(v) = op {
        if let Some(J::Array(a)) = walk(root, path) {
            a.push(v.clone());
        }
        return;
    }
    if let Op::Order(ids) = op {
        if let Some(J::Array(a)) = walk(root, path) {
            let at = |e: &J| ids.iter().position(|id| id_of(e) == Some(*id));
            // Чего в порядке нет — в конце.
            a.sort_by_key(|e| at(e).unwrap_or(usize::MAX));
        }
        return;
    }
    let Some((last, parent)) = path.split_last() else {
        if let Op::Set(v) = op {
            *root = v.clone();
        }
        return;
    };
    let Some(node) = walk(root, parent) else {
        return;
    };
    match (last, op, node) {
        (Seg::Key(k), Op::Set(v), J::Object(m)) => {
            m.insert(k.clone(), v.clone());
        }
        (Seg::Key(k), Op::Remove, J::Object(m)) => {
            m.remove(k);
        }
        (Seg::Index(i), Op::Set(v), J::Array(a)) => {
            if let Some(x) = a.get_mut(*i) {
                *x = v.clone();
            }
        }
        (Seg::Id(id), Op::Set(v), J::Array(a)) => {
            if let Some(x) = a.iter_mut().find(|e| id_of(e) == Some(*id)) {
                *x = v.clone();
            }
        }
        (Seg::Id(id), Op::Remove, J::Array(a)) => a.retain(|e| id_of(e) != Some(*id)),
        _ => {}
    }
}

/// Правки кодов действий из боя — на корабли мира (до полей боя, [`World::apply_combat`]).
pub(crate) fn apply_patches(w: &mut World, patches: &[(ShipId, Vec<Patch>)]) {
    for (id, list) in patches {
        let Some(s) = w.ships.get_mut(id) else {
            continue;
        };
        let Ok(mut j) = serde_json::to_value(&*s) else {
            continue;
        };
        for p in list {
            apply(&mut j, p);
        }
        match serde_json::from_value::<Ship>(j) {
            Ok(n) => *s = n,
            Err(e) => w
                .script_log
                .push(format!("правки кода действия у корабля {id}: {e}")),
        }
    }
}

impl Fight<'_> {
    /// Исполнить `run` над миром, в котором корабли боя — копии боя (см. шапку модуля).
    pub(crate) fn with_world<R>(&mut self, run: impl FnOnce(&mut World) -> R) -> R {
        self.with_world_updates(None, run)
    }

    pub(crate) fn with_world_updates<R>(
        &mut self,
        changed_ship: Option<ShipId>,
        run: impl FnOnce(&mut World) -> R,
    ) -> R {
        let k = self.step.get();
        self.settle();
        let ids: Vec<ShipId> = self.work.keys().copied().collect();
        let mut pre = Vec::with_capacity(ids.len());
        for id in &ids {
            // Погибший и разбитый стоят там, где разбиты, севший и ушедший раньше — в последнем узле своего пути.
            let at = (self.at(*id, k))
                .or_else(|| self.place(*id, self.dead.get(id).copied().unwrap_or(k), false))
                .or_else(|| {
                    let s = self.work.get(id)?;
                    crate::targets::in_space(s).then(|| self.last_pos(*id, k))
                });
            let (Some(w), Some(c)) = (self.w.ships.get_mut(id), self.work.get_mut(id)) else {
                continue;
            };
            std::mem::swap(w, c);
            let home = (w.x, w.y);
            if let Some((x, y)) = at {
                (w.x, w.y) = (x, y);
            }
            if let Some(m) = self.moved.get_mut(id) {
                m.swap(w);
            }
            pre.push((*id, home, w.clone()));
        }
        let aside = self.show_aside();
        // На время события передаём живые астероиды и их генератор.
        let positions: Vec<_> = self.rocks.list.iter().map(|a| a.pos()).collect();
        if let Some(st) = self.w.stars.get_mut(&self.star) {
            std::mem::swap(&mut st.asteroids, &mut self.rocks.list);
            std::mem::swap(&mut st.rng, &mut self.rocks.rng.0);
        }
        let flying: Vec<crate::missile::Missile> = self
            .flights
            .iter()
            .filter(|f| !f.gone)
            .map(|f| f.m.clone())
            .collect();
        let missiles = self
            .w
            .stars
            .get_mut(&self.star)
            .map(|st| std::mem::replace(&mut st.missiles, flying));
        let saved = (
            self.w.ai.next_item_id,
            self.w.ai.rng,
            self.w.ai.next_missile,
        );
        (
            self.w.ai.next_item_id,
            self.w.ai.rng,
            self.w.ai.next_missile,
        ) = (self.out.next_item, self.out.galaxy_rng, self.next_missile);
        let runs = self.w.act_runs;
        let fallen = self.dead.clone();
        let roster = self.w.ships.ids_in(self.star);
        // Кадр плёнки шага боя — для эффектов скриптов (`World::film_step`).
        let film = self.w.film_step;
        let frame =
            (k as f64 * f64::from(mv_film::FRAMES - 1) / self.steps.max(1) as f64).round() as u16;
        self.w.film_step = Some((self.star, frame));
        let r = self.with_fire_frame(run);
        self.w.film_step = film;
        (self.out.next_item, self.out.galaxy_rng, self.next_missile) = (
            self.w.ai.next_item_id,
            self.w.ai.rng,
            self.w.ai.next_missile,
        );
        (
            self.w.ai.next_item_id,
            self.w.ai.rng,
            self.w.ai.next_missile,
        ) = saved;
        if let (Some(st), Some(m)) = (self.w.stars.get_mut(&self.star), missiles) {
            std::mem::swap(&mut st.asteroids, &mut self.rocks.list);
            std::mem::swap(&mut st.rng, &mut self.rocks.rng.0);
            self.rocks.script_jumps(k, &positions);
            let seen = std::mem::replace(&mut st.missiles, m);
            // На шаге могут поменяться не только модули. ShuNukes задаёт хозяина
            // сразу после SpawnMissile. Начало дорожки — этот же кадр.
            let old = self.flights.len();
            self.read_script_missiles(seen, frame);
            // Снаряд кода, ещё не пущенный самой функцией, стартует сразу, на этом шаге.
            for i in old..self.flights.len() {
                self.start(i, k, k + 1);
            }
        }
        let ran = self.w.act_runs != runs;
        self.hide_aside(aside);
        let (mut stopped, mut turned) = (Vec::new(), Vec::new());
        for (id, home, before) in pre {
            let (Some(w), Some(c)) = (self.w.ships.get_mut(&id), self.work.get_mut(&id)) else {
                // Код события уже убрал корабль. Устаревшая копия не участвует
                // в следующих шагах и не должна попасть обратно в мир.
                self.work.remove(&id);
                self.moved.remove(&id);
                self.dead.insert(id, k);
                continue;
            };
            // Координаты подключённого корабля применит новый план, включая движение
            // после события. Не затираем его конец точкой появления в поздних правках.
            let mut before = before;
            let was = (before.order, before.ai.absolute);
            if self.out.reconnected.contains_key(&id) {
                (before.x, before.y) = (w.x, w.y);
            }
            if (ran || changed_ship == Some(id))
                && before != *w
                && let (Ok(before), Ok(after)) =
                    (serde_json::to_value(&before), serde_json::to_value(&*w))
            {
                let mut out = Vec::new();
                diff(&before, &after, &mut Vec::new(), &mut out);
                if !self.out.reconnected.contains_key(&id) {
                    out.extend(crate::combat::order_patches(was, (w.order, w.ai.absolute)));
                }
                if !out.is_empty() {
                    match self.out.patches.iter_mut().find(|(s, _)| *s == id) {
                        Some((_, list)) => list.extend(out),
                        None => self.out.patches.push((id, out)),
                    }
                }
            }
            if !crate::combat::broken(&before) && crate::combat::broken(w) {
                stopped.push(id);
            }
            if was.0 != w.order {
                turned.push((id, was.0, w.order));
            }
            if let Some(m) = self.moved.get_mut(&id) {
                m.swap(w);
            }
            std::mem::swap(w, c);
            // Положение копии боя — её собственное (без плана по нему считается точка шага, [`Fight::at`]).
            (w.x, w.y) = home;
        }
        for (id, was, order) in turned {
            self.order_changed(id, was, order);
        }
        self.newcomers(&roster);
        // Убитых выстрелом или уроном из кода нашёл вложенный бой, а пути кораблей — у этого.
        let lost: Vec<ShipId> = (self.out.dead.iter().map(|d| d.0))
            .filter(|id| !fallen.contains_key(id))
            .collect();
        for id in lost {
            self.docking_lost(id);
        }
        // Разбитый кодом (`HullHP`) дальше по пути не идёт.
        for id in stopped {
            if !self.dead.contains_key(&id) && !self.off_space(id) {
                self.halt_from(id, k);
            }
        }
        // Разбитый `HullHP` посреди плёнки: ссылки на него сняты, как при гибели.
        for id in std::mem::take(&mut self.forgotten) {
            if self.work.get(&id).is_some_and(crate::combat::broken) {
                self.clear_refs(id);
            }
        }
        // Погибший раньше и оживлённый этим кодом остаётся на месте гибели ([`Self::rise`]).
        for (id, step) in fallen.into_iter().filter(|&(_, step)| step < k) {
            if !self.dead.contains_key(&id) {
                self.halt_from(id, step);
            }
        }
        r
    }

    /// Корабли, которых код привёл в список звезды посреди шага: дела кораблей
    /// этого же шага и всех следующих их касаются. Пути без `ShipConnect` у них нет — стоят на месте.
    fn newcomers(&mut self, was: &[ShipId]) {
        let now = self.w.ships.ids_in(self.star);
        if now.as_slice() == was {
            return;
        }
        let mut new: Vec<&Ship> = (now.iter())
            .filter(|id| !was.contains(id) && !self.work.contains_key(id))
            .filter_map(|id| self.w.ships.get(id))
            .filter(|s| crate::targets::in_space(s))
            .collect();
        new.sort_by_key(|s| (s.list_pos, s.id));
        for s in new {
            self.work.insert(s.id, s.clone());
            self.order.push(s.id);
        }
    }

    /// `OnStep` шага `step` посреди боя: корабли — копии боя, предметы — уничтоженные за сутки
    /// пропускаются.
    pub(crate) fn on_step(&mut self, step: i32) {
        if !self.w.act_step_wanted(self.star, &self.work, step) {
            return;
        }
        let (star, gone) = (self.star, self.gone.clone());
        self.with_world(|w| w.act_step(star, step, &gone));
    }

    /// Возьмёт ли событие `ev` с параметром `param` хоть один код корабля боя `ship` (рассылка К). Обмен боя с миром
    /// копирует все корабли звезды, поэтому фильтр кодов смотрится до него.
    pub(crate) fn act_takes(&self, ship: ShipId, ev: u8, param: i32) -> bool {
        ship != 0
            && self.w.ships.contains_key(&ship)
            && (self.work.get(&ship)).is_some_and(|s| self.w.act_takes(s, ev, param))
    }

    /// Событие кораблю `ship` (рассылка К) посреди боя; без кодов действий — параметр как был.
    pub(crate) fn event(&mut self, ship: ShipId, f: Fire) -> i32 {
        if !self.act_takes(ship, f.ev, f.param) {
            return f.param;
        }
        self.with_world(|w| w.ship_event(ship, f.ev, f.o1, f.o2, f.param))
    }

    /// Рассылки П и Д предмета (`data_first` — сначала Д) посреди боя.
    pub(crate) fn item_event(
        &mut self,
        (kind, name, id): (u8, &str, u32),
        ship: ShipId,
        f: Fire,
        data_first: bool,
    ) -> i32 {
        if !self.w.item_takes(kind, name, id, f.ev, f.param) {
            return f.param;
        }
        let name = name.to_string();
        self.with_world(|w| w.item_event((kind, &name, id), ship, f, data_first))
    }

    /// Событие износа `ev` посреди боя.
    pub(crate) fn wear_event(&mut self, ship: ShipId, ev: u8, item: u32, x: f64) -> f64 {
        if !self.act_takes(ship, ev, 0) {
            return x;
        }
        self.with_world(|w| w.wear_event(ship, ev, item, x))
    }

    pub(crate) fn wear_item(&mut self, t: ShipId, art: bool, i: usize, x: f64, ev: u8) {
        let Some(s) = self.work.get(&t) else {
            return;
        };
        let Some(x) = self.w.battle_wear_x(s, art, i, x) else {
            return;
        };
        let list = if art {
            &s.gear.artifacts
        } else {
            &s.gear.equipment
        };
        let id = list[i].id;
        let x = self.wear_event(t, ev, id, x);
        let Some(s) = self.work.get_mut(&t) else {
            return;
        };
        let list = if art {
            &s.gear.artifacts
        } else {
            &s.gear.equipment
        };
        let Some(i) = crate::wear::item_index(list, i, id) else {
            return;
        };
        self.w.apply_battle_wear(s, art, i, x);
    }

    /// Круг «износа по снаряжению» цели `t` величиной `x`; `reduce` — сканерный случай ReduceEngine:
    /// по снаряжению с половиной, затем двигателю `15 · x`.
    pub(crate) fn wear_round(&mut self, t: ShipId, x: f64, reduce: bool, rng: &mut ShipRng) {
        let Some(s) = self.work.get(&t) else {
            return;
        };
        let list = crate::wear::battle_gear_list(
            self.w,
            s,
            if reduce {
                self.w.rules.balance.swarm.reduce * x
            } else {
                x
            },
            rng,
        );
        for (art, i, id, y) in list {
            let Some(s) = self.work.get(&t) else { return };
            let items = if art {
                &s.gear.artifacts
            } else {
                &s.gear.equipment
            };
            if let Some(i) = crate::wear::item_index(items, i, id) {
                self.wear_item(t, art, i, y, ON_REDUCE_EQ_BATTLE);
            }
        }
        if reduce {
            let eng = self.work.get(&t).and_then(|b| {
                b.gear
                    .equipment
                    .iter()
                    .position(|i| i.kind == crate::speed::ENGINE && i.installed && !i.broken)
            });
            if let Some(i) = eng {
                self.wear_item(
                    t,
                    false,
                    i,
                    self.w.rules.balance.swarm.engine * x,
                    ON_REDUCE_EQ_BATTLE,
                );
            }
        }
    }
}
