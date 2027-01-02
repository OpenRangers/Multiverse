//! Подбор предметов грузовым крюком по шагам дня.
//!
//! Корабль с годным крюком и непустым списком «что подобрать» на каждом шаге, где втягивает предмет, не двигается по
//! пути: положение на конец дня — узел с номером «число шагов − простой». Предмет за шаг приближается к кораблю по
//! формуле втягивания; ближе 5 единиц — подбирается, а корабль сдвигается к предмету на 0,01. Сдвиг копится от
//! последнего шага пути и остаётся в положении конца дня, если после последнего втягивания корабль по пути не шёл.
//! Цель, которой уже нет в звезде, снимается без простоя, перебор продолжается. Спор за предмет: у пары «корабль,
//! первый предмет его списка» с наименьшим расстоянием на начало дня втягивание обычное, другие корабли тянут этот
//! предмет медленнее.

use crate::model::*;
use crate::path::dist;
use crate::plan::Plan;
use crate::speed::lerp_clamped;
use std::collections::BTreeMap;

/// Ключ пути втягиваемого предмета: шаг дня и точка после него.
pub type PullKey = (usize, (f64, f64));

/// Итог подбора за день звезды.
#[derive(Default)]
pub struct HookDay {
    /// Простой каждого корабля, шагов.
    pub idle: BTreeMap<ShipId, usize>,
    /// Шаги простоя каждого корабля по возрастанию (для плёнки).
    pub idle_at: BTreeMap<ShipId, Vec<usize>>,
    /// Новые положения втянутых, но не подобранных предметов.
    pub moved: BTreeMap<u32, (f64, f64)>,
    /// Подобранные предметы: корабль и предмет.
    pub picked: Vec<(ShipId, u32)>,
    /// Шаг подбора (с 0, как у боя) и точка предмета в этот момент — по предмету (для плёнки).
    pub picked_at: BTreeMap<u32, (usize, (f64, f64))>,
    /// Путь втягиваемых предметов для плёнки: (шаг, точка после него); перед первым шагом втягивания и после паузы —
    /// (шаг − 1, прежняя точка).
    pub pulls: BTreeMap<u32, Vec<PullKey>>,
    /// Списки «что подобрать» после дня (у ставших пустыми — пустые).
    pub lists: BTreeMap<ShipId, Vec<u32>>,
    /// Сдвиг к предмету, оставшийся в положении конца дня (после последнего втягивания шагов пути не было).
    pub shift: BTreeMap<ShipId, (f64, f64)>,
}

struct Hook {
    id: ShipId,
    radius: f64,
    vmax: f64,
    vmin: f64,
    list: Vec<u32>,
    idle: usize,
    /// Сдвиг корабля к предметам, накопленный с последнего шага пути.
    shift: (f64, f64),
    /// Шагов пути, пройденных к последнему сдвигу.
    mark: usize,
    /// Посадка, прыжок, дыра: предмет списка хоть раз лежал в радиусе крюка от узла оставшегося пути —
    /// дальше цели рассматриваются как обычно.
    engaged: bool,
    /// Корабль игрока сперва подъезжает ближе.
    player: bool,
    /// Станция при втягивании не сдвигается.
    still: bool,
}

/// Запись предмета трюма по предмету в космосе, когда полной записи нет (предмет из сейва, обломки, узлы): номер, вид,
/// масса, производитель, цена, серия доминаторов, имя данных.
fn gear_of(i: &crate::look::SpaceItem, price: i32) -> GearItem {
    GearItem {
        id: i.id,
        kind: i.kind,
        size: if i.kind == 69 {
            i.count.max(i.size)
        } else {
            i.size
        },
        // Стопка: число счётного — своё, «россыпь» — флаг предмета звезды.
        count: if i.kind == 75 { i.count } else { 0 },
        // У товара флаг — «естественный», он остаётся у груза.
        scatter: (matches!(i.kind, 69 | 75) || i.kind <= 7) && i.flag,
        owner: i.owner,
        price,
        dom_series: i.dom_series,
        name: i.config_name.clone(),
        faction: i.faction.clone(),
        condition: 100.0,
        ..GearItem::default()
    }
}

impl World {
    /// Запись предмета `id` в космосе звезды `star` для карточки `InfoItem`: поля предмета звезды
    /// и цена из её записи ИИ — та же запись, что попадёт в трюм при подборе.
    pub fn space_item_gear(&self, star: StarId, id: u32) -> Option<GearItem> {
        let st = self.stars.get(&star)?;
        let i = st.items.iter().find(|i| i.id == id)?;
        // Полная запись выброшенного снаряжения (техуровень, состояние, модули) — та, что ляжет в трюм при подборе.
        // Без неё имя «<Type> радар» теряло первое слово: в космосе «радар», в трюме «Квантовый радар».
        if let Some(g) = self.ai.space_gear.get(&id) {
            let mut g = g.clone();
            g.installed = false;
            g.target = (0, 0);
            return Some(g);
        }
        let price = st
            .ai
            .items
            .iter()
            .find(|a| a.id == id)
            .map_or(0, |a| a.price);
        Some(gear_of(i, price))
    }

    /// То же для всех предметов звезды `star` за один проход, в порядке её списка.
    pub fn space_items_gear(&self, star: StarId) -> Vec<GearItem> {
        let Some(st) = self.stars.get(&star) else {
            return Vec::new();
        };
        let mut prices = std::collections::BTreeMap::new();
        for a in &st.ai.items {
            prices.entry(a.id).or_insert(a.price);
        }
        let gear = |i: &crate::look::SpaceItem| match self.ai.space_gear.get(&i.id) {
            Some(g) => GearItem {
                installed: false,
                target: (0, 0),
                ..g.clone()
            },
            None => gear_of(i, prices.get(&i.id).copied().unwrap_or(0)),
        };
        st.items.iter().map(gear).collect()
    }
}

/// Действия раскладок копии `s` при подборе и перегрузе: артефакты там не раскладываются, холостых событий у них нет.
fn gear_log(s: &Ship, mut log: crate::ai::buy::WearLog) -> crate::ai::buy::WearLog {
    log.retain(|id| !s.gear.artifacts.iter().any(|a| a.id == id));
    log
}

/// Предмет в трюм не надетым: артефакты (виды 8…41) — к артефактам, прочее — к снаряжению.
fn put_in_hold(s: &mut Ship, mut it: GearItem) {
    it.installed = false;
    it.target = (0, 0);
    if crate::shipcmd::ARTIFACTS.contains(&it.kind) {
        s.gear.artifacts.push(it);
    } else {
        s.gear.equipment.push(it);
    }
}

impl World {
    /// Перегруз корабля ИИ: не игрок, не дрон,
    /// свободное место < 0 — раскладка, сброс (в обычном космосе, тяги разлёта генератора корабля), раскладка. `None` —
    /// перегруза нет (ничего не делалось); `Some(true)` — места так и нет, список подбора надо очистить.
    ///
    /// События — по ходу дела: 45 и 44 первой раскладки, у каждого
    /// выброшенного 45 (был надет) и 33, затем 45 и 44 второй. Каждый шаг берёт корабль из мира — таким, каким его оставил код событий.
    pub(crate) fn overload_fix(&mut self, id: ShipId) -> Option<bool> {
        let s = self.ships.get(&id)?;
        if s.player.is_some()
            || s.human
            || s.ai.drone.is_some()
            || crate::ai::items::free_space(s) >= 0
        {
            return None;
        }
        self.arrange_now(id);
        let Some(mut c) = self.ships.get(&id).cloned() else {
            return Some(true);
        };
        let mut rng = crate::ai::rng::ShipRng(c.ai.rng);
        let shed = crate::ai::overload::shed(
            &crate::ai::view::View::new(self),
            &c,
            &mut rng,
            self.ai.next_item_id,
        );
        if let Some(o) = &shed {
            o.apply(&mut c);
            c.ai.rng = rng.0;
            self.ships.insert(id, c);
            self.refresh_without_slots(id);
            // Выброшенное вынуто из корабля — затем летит (события 45 и 33 видят корабль без него).
            self.overload_out(id, o);
            self.arrange_now(id);
        }
        Some(
            self.ships
                .get(&id)
                .is_none_or(|s| crate::ai::items::free_space(s) <= 0),
        )
    }

    /// Раскладка корабля `id` при подборе и перегрузе — сразу в мир, с пересчётом показателей
    /// и событиями 45 и 44. Только снаряжение: артефакты раскладывает общая часть следующих суток.
    fn arrange_now(&mut self, id: ShipId) {
        let Some(mut c) = self.ships.get(&id).cloned() else {
            return;
        };
        let (gear, arts) = (c.gear.equipment.clone(), c.gear.artifacts.clone());
        crate::ai::buy::arrange(&crate::ai::view::View::new(self), &mut c);
        c.gear.artifacts = arts;
        let changed = c.gear.equipment != gear;
        let log = std::mem::take(&mut c.ai.wear_log);
        let log = gear_log(&c, log);
        if changed || !log.is_empty() {
            let before = self.ships.insert(id, c);
            self.refresh_without_slots(id);
            if let Some(b) = before {
                self.wear_replay(id, &b, &log);
            }
        }
    }

    /// Начало полного пересчёта показателей корабля: надетое, для вида чего у
    /// корабля теперь 0 мест, снимается (кроме бака и двигателя, событий скрипта нет), а из списка подбора уходит всё,
    /// что захват взять не может: после починки захвата старые цели не оживают.
    pub(crate) fn recount_gear(&mut self, id: ShipId) {
        let off = self.ships.get(&id).map_or(Vec::new(), |s| self.slotless(s));
        if !off.is_empty()
            && let Some(s) = self.ships.get_mut(&id)
        {
            for i in off {
                s.gear.equipment[i].installed = false;
            }
        }
        // Список — уже по оставшемуся захвату.
        if let Some(list) = self.ships.get(&id).and_then(|s| self.kept_pickups(s))
            && let Some(s) = self.ships.get_mut(&id)
        {
            s.ai.pickups = list;
        }
    }

    /// Места в списке снаряжения надетых радара, сканера, дроида, захвата и генератора защиты, мест для которых у корабля
    /// нет; орудийных мест меньше одного не бывает. Без корпуса мест не считаем.
    pub(crate) fn slotless(&self, s: &Ship) -> Vec<usize> {
        let eq = &s.gear.equipment;
        let small = |i: &GearItem| i.installed && (45..=49).contains(&i.kind);
        if !eq.iter().any(small) || !eq.iter().any(|i| i.kind == crate::speed::HULL) {
            return Vec::new();
        }
        let slots = self.slot_counts(s).gear;
        (0..eq.len())
            .filter(|&i| small(&eq[i]) && slots[usize::from(eq[i].kind - 43)] == 0)
            .collect()
    }

    /// Список подбора корабля без того, что его захват взять не может: захвата нет, он сломан или не годен
    /// по технологии — пусто; мощность меньше веса, «пример астероида»; у корабля не игрока — ещё именной предмет скрипта,
    /// спутник, помеченный к уничтожению. Расстояние не важно, порядок прежний. `None` — список не изменился. Предмета
    /// уже нет в звезде — его снимает шаг крюка.
    pub(crate) fn kept_pickups(&self, s: &Ship) -> Option<Vec<u32>> {
        if s.ai.pickups.is_empty() {
            return None;
        }
        let hook = (s.gear.equipment.iter())
            .find(|i| i.kind == 48 && i.installed && !i.broken && self.usable_by_tech(s, i));
        let Some(hook) = hook else {
            return Some(Vec::new());
        };
        let power = self.hook_strength(s, hook).max(0);
        let npc = !self.is_player_ship(s);
        let items = self.stars.get(&s.star).map_or(&[][..], |st| &st.items);
        let fits = |id: &u32| {
            items.iter().find(|i| i.id == *id).is_none_or(|it| {
                power >= it.size
                    && !it.config_name.contains("ExampleAsteroid")
                    && !(npc
                        && (it.kind == crate::storage_page::SATELLITE
                            || crate::aim::named_script_item(self, it.id)
                            || self
                                .ai
                                .space_gear
                                .get(&it.id)
                                .is_some_and(|g| g.destroy > 0)))
            })
        };
        let list: Vec<u32> = s.ai.pickups.iter().copied().filter(fits).collect();
        (list.len() != s.ai.pickups.len()).then_some(list)
    }

    pub(crate) fn motion_pickups(&mut self, ids: &[ShipId]) {
        for id in ids {
            let Some(s) = self.ships.get(id).filter(|s| !s.ai.pickups.is_empty()) else {
                continue;
            };
            let hook = s.gear.equipment.iter().any(|i| i.kind == 48 && i.installed);
            if !hook || self.is_player_ship(s) {
                self.recount_gear(*id);
            }
        }
    }

    /// Проверка перегруза на шаге движения. У нас
    /// начальный перегруз проверяется перед первым шагом, новый перегруз от подбора — на его шаге. Корабли идут по
    /// порядку списка. Только в обычном космосе (на планете и у станции сброса нет); места нет — список подбора очищается.
    /// При чите «стазис» проверки нет.
    pub(crate) fn motion_overload(&mut self, ids: &[ShipId]) {
        if self.cheat_stasis() {
            return;
        }
        let mut order: Vec<ShipId> = ids
            .iter()
            .copied()
            .filter(|id| {
                // Для этого условия нужны только поля самого корабля.
                self.ships
                    .get(id)
                    .is_some_and(|s| s.in_space() && s.docked.is_none())
            })
            .collect();
        order.sort_by_key(|id| (self.ships[id].list_pos, *id));
        for id in order {
            if self.overload_fix(id) == Some(true)
                && let Some(s) = self.ships.get_mut(&id)
            {
                s.ai.pickups.clear();
            }
        }
    }

    /// Предметы звезды корабля, которые его захват «может взять»: годный захват,
    /// мощность не меньше веса, не «пример астероида», не спутник, не недавно выброшенный этим кораблём; расстояние не
    /// важно. Для курсора `Take` и отметок клиента.
    pub fn takeable_items(&self, sid: ShipId) -> Vec<u32> {
        let Some(s) = self.ships.get(&sid) else {
            return Vec::new();
        };
        let Some(st) = self.stars.get(&s.star) else {
            return Vec::new();
        };
        let v = crate::ai::view::View::new(self);
        st.items
            .iter()
            .filter(|it| crate::aim::player_hook_takes(&v, s, it) && !s.ai.dropped.contains(&it.id))
            .map(|it| it.id)
            .collect()
    }

    /// Параметры крюка корабля: радиус, наибольшая и наименьшая скорости втягивания.
    pub fn hook_params(&self, s: &Ship) -> Option<(f64, f64, f64)> {
        let h = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == 48 && i.installed && !i.broken && self.usable_by_tech(s, i))?;
        let radius = self.hook_radius(s, h);
        let art = self.artifact_bonus(
            s,
            18,
            ("kArtefactHookSpeed", 1.0),
            ("kArtefactHookSpeedEx", 1.0),
        );
        let vmax = (h.hook_max + art + f64::from(self.ship_bonus(s, "bonHookMaxSpeed")))
            .max(self.rules.balance.swarm.speed);
        let vmin = (h.hook_min + art + f64::from(self.ship_bonus(s, "bonHookMinSpeed")))
            .max(self.rules.balance.swarm.speed);
        Some((radius, vmax, vmin))
    }

    /// Сила захвата для подбора.
    pub(crate) fn hook_strength(&self, s: &Ship, h: &GearItem) -> i32 {
        let bonus = self.artifact_bonus(s, 18, ("kArtefactHook", 30.0), ("kArtefactHookEx", 30.0));
        i32::from(h.hook_power) + self.ship_bonus(s, "bonHook") + bonus.round_ties_even() as i32
    }

    /// Круг захвата на экране системы виден и при поломке.
    /// Для действия нужен исправный захват, это отдельно проверяют hook_params и takeable_items.
    pub fn hook_circle(&self, s: &Ship) -> Option<f64> {
        s.gear
            .equipment
            .iter()
            .find(|i| i.kind == 48 && i.installed)
            .map(|h| self.hook_radius(s, h))
    }

    pub(crate) fn hook_radius(&self, s: &Ship, h: &GearItem) -> f64 {
        f64::from(h.hook_range)
            + f64::from(self.ship_bonus(s, "bonHookRadius"))
            + self.artifact_bonus(
                s,
                18,
                ("kArtefactHookRaduis", 25.0),
                ("kArtefactHookRaduisEx", 25.0),
            )
    }

    /// Путь крюков без боя, для отдельного расчёта движения.
    pub fn simulate_hooks(
        &self,
        star: StarId,
        ids: &[ShipId],
        plans: &BTreeMap<ShipId, Plan>,
        steps: usize,
    ) -> HookDay {
        let mut hooks = HookRun::new(self, star, ids);
        for k in 0..steps {
            hooks.step(&self.ships, plans, k, &BTreeMap::new(), &[]);
        }
        hooks.finish(plans, steps)
    }
}

#[derive(Default)]
pub(crate) struct HookRun {
    swarm: crate::balance::Swarm,
    hooks: Vec<Hook>,
    items: BTreeMap<u32, (f64, f64)>,
    contest: Option<(ShipId, u32, f64)>,
    /// Предметы с пометкой «уничтожить» (игрок может на них нацелиться).
    doomed: Vec<u32>,
    day: u32,
    pub(crate) out: HookDay,
}

impl HookRun {
    pub(crate) fn new(world: &World, star: StarId, ids: &[ShipId]) -> Self {
        let Some(st) = world.stars.get(&star) else {
            return Self::default();
        };
        // Лежащее у звезды сгорает до выбора пары спора и до первого шага.
        let cool = |i: &&crate::look::SpaceItem| {
            i.x * i.x + i.y * i.y >= st.damage_radius * st.damage_radius
        };
        let items: BTreeMap<u32, (f64, f64)> = (st.items.iter().filter(cool))
            .map(|i| (i.id, (i.x, i.y)))
            .collect();
        let mut hooks: Vec<Hook> = Vec::new();
        for &id in ids {
            let s = &world.ships[&id];
            if s.ai.pickups.is_empty() || s.hyper || s.planet.is_some() || s.docked.is_some() {
                continue;
            }
            let Some((radius, vmax, vmin)) = world.hook_params(s) else {
                continue;
            };
            hooks.push(Hook {
                id,
                radius,
                vmax,
                vmin,
                list: (s.ai.pickups.iter().copied())
                    .filter(|p| items.contains_key(p) || !st.items.iter().any(|i| i.id == *p))
                    .collect(),
                idle: 0,
                shift: (0.0, 0.0),
                mark: 0,
                engaged: false,
                player: world.is_player_ship(s),
                still: s.is_station(),
            });
        }
        if hooks.is_empty() {
            return Self::default();
        }
        // Спор за предмет: среди кораблей с непустым списком — пара «корабль, первый предмет списка» с
        // наименьшим квадратом расстояния на начало дня (при равенстве — раньше по списку звезды).
        let mut contest: Option<(ShipId, u32, f64)> = None;
        for h in &hooks {
            let s = &world.ships[&h.id];
            let Some(&(ix, iy)) = h.list.first().and_then(|i| items.get(i)) else {
                continue;
            };
            let d2 = (s.x - ix).powi(2) + (s.y - iy).powi(2);
            if contest.is_none_or(|c| d2 < c.2) {
                contest = Some((h.id, h.list[0], d2));
            }
        }
        Self {
            hooks,
            items,
            contest,
            day: world.day,
            swarm: world.rules.balance.swarm.clone(),
            doomed: (st.items.iter())
                .map(|i| i.id)
                .filter(|i| world.ai.space_gear.get(i).is_some_and(|g| g.destroy > 0))
                .collect(),
            out: HookDay::default(),
        }
    }

    pub(crate) fn step(
        &mut self,
        ships: &BTreeMap<ShipId, Ship>,
        plans: &BTreeMap<ShipId, Plan>,
        step: usize,
        dead: &BTreeMap<ShipId, usize>,
        gone: &[u32],
    ) {
        for h in &mut self.hooks {
            let id = h.id;
            let Some(s) = ships.get(&id) else { continue };
            if dead.contains_key(&id) {
                continue;
            }
            h.list
                .retain(|i| s.ai.pickups.contains(i) && !gone.contains(i));
            // Захват сломался от попадания или износа — остальные цели пропадают сразу.
            if !(s.gear.equipment.iter()).any(|i| i.kind == 48 && i.installed && !i.broken) {
                h.list.clear();
            }
            if h.list.is_empty() {
                continue;
            }
            // Положение корабля на этом шаге: узел с номером `шаг − простой` плюс сдвиг к предметам, накопленный
            // с последнего шага пути (шаг пути сдвиг сбрасывает).
            let done = step.saturating_sub(h.idle);
            let moves = plans.get(&id).map_or(0, |p| done.min(p.nodes.len()));
            if moves != h.mark {
                h.shift = (0.0, 0.0);
                h.mark = moves;
            }
            let (bx, by) = match plans.get(&id) {
                Some(p) if moves > 0 => (p.nodes[moves - 1].x, p.nodes[moves - 1].y),
                Some(p) => (p.start.x, p.start.y),
                None => (s.x, s.y),
            };
            let (px, py) = (bx + h.shift.0, by + h.shift.1);
            // Посадка, прыжок, дыра: цели не рассматриваются, пока ни один предмет списка не лежит в
            // радиусе крюка от какого-либо узла оставшегося пути, кроме последнего (текущее положение — не узел:
            // корабль, уходящий от предмета, его не тянет); когда хоть раз лёг — дальше как обычно, даже если
            // соседи утащили предмет от пути.
            if !h.engaged
                && matches!(
                    s.order.kind,
                    OrderKind::Land | OrderKind::Jump | OrderKind::Hole
                )
            {
                let rest = plans.get(&id).map_or(&[][..], |p| {
                    let last = p.nodes.len().saturating_sub(1);
                    &p.nodes[moves.min(last)..last]
                });
                let near = h
                    .list
                    .iter()
                    .filter_map(|i| self.items.get(i))
                    .any(|&(ix, iy)| rest.iter().any(|n| dist((n.x, n.y), (ix, iy)) <= h.radius));
                if !near {
                    continue;
                }
                h.engaged = true;
            }
            // Корабль игрока сперва едет ближе: тянет, только когда со следующего узла пути предмет в
            // радиусе, а узел за ним не ближе к предмету. Путь кончился — сразу.
            if h.player
                && let Some(nodes) = plans.get(&id).map(|p| &p.nodes[moves..])
                && let Some(next) = nodes.first()
            {
                let nearest = (h.list.iter())
                    .filter_map(|i| self.items.get(i))
                    .any(|&at| {
                        let d = dist((next.x, next.y), at);
                        d <= h.radius
                            && nodes.get(1).is_none_or(|n| {
                                let after = dist((n.x, n.y), at);
                                after >= d || after > h.radius
                            })
                    });
                if !nearest {
                    continue;
                }
            }
            let r = f64::from((id.wrapping_add(self.day)) % self.swarm.jitter + self.swarm.offset)
                / self.swarm.scale;
            let mut k = h.list.len();
            while k > 0 {
                k -= 1;
                let item = h.list[k];
                let Some(&(ix, iy)) = self.items.get(&item) else {
                    // Цели уже нет в звезде (подобрал другой корабль): убрать из списка без простоя, перебор
                    // продолжается.
                    h.list.remove(k);
                    continue;
                };
                let d = dist((px, py), (ix, iy));
                if d > h.radius {
                    continue;
                }
                if d < self.swarm.near {
                    self.items.remove(&item);
                    self.out.picked.push((id, item));
                    self.out.picked_at.insert(item, (step, (ix, iy)));
                    h.list.remove(k);
                } else {
                    // Чужой предмет пары спора тянется медленнее: `2,5 − линейно(d; 0 → 1, радиус → 2)`.
                    let rival = self.contest.is_some_and(|c| c.1 == item && c.0 != id);
                    let pull = if rival {
                        self.swarm.pull - lerp_clamped(d, 0.0, 1.0, h.radius, self.swarm.edge)
                    } else {
                        lerp_clamped(d, 0.0, h.vmax, h.radius, h.vmin)
                    };
                    let mut nd = (d - pull - r).max(1.0);
                    if self.doomed.contains(&item) {
                        nd = nd.max(0.99 * d);
                    }
                    let (ux, uy) = ((px - ix) / d, (py - iy) / d);
                    let np = (px - ux * nd, py - uy * nd);
                    let keys = self.out.pulls.entry(item).or_default();
                    // Летящий уже сдвинут этим шагом ([`Self::put_item`]): точка шага — после крюка.
                    if keys.last().is_some_and(|k| k.0 == step) {
                        keys.pop();
                    }
                    if keys.last().is_none_or(|&(k, _)| k + 1 < step) {
                        keys.push((step.saturating_sub(1), (ix, iy)));
                    }
                    keys.push((step, np));
                    self.items.insert(item, np);
                    self.out.moved.insert(item, np);
                    // Корабль сдвигается к предмету на 0,01, станция стоит.
                    if !h.still {
                        h.shift.0 += -ux * 0.01;
                        h.shift.1 += -uy * 0.01;
                    }
                    if nd < self.swarm.near {
                        self.items.remove(&item);
                        self.out.picked.push((id, item));
                        self.out.picked_at.insert(item, (step, np));
                        h.list.remove(k);
                    }
                }
                h.idle += 1;
                self.out.idle_at.entry(id).or_default().push(step);
                break;
            }
        }
    }

    /// Выброшенный предмет на шаге `step` встал в список звезды или пролетел шаг: крюк берёт его отсюда. Отпущенный крюком
    /// летит дальше к своей точке — и в плёнке, и в итоге суток.
    pub(crate) fn put_item(&mut self, id: u32, step: usize, at: (f64, f64)) {
        if self.hooks.is_empty() {
            return;
        }
        self.items.insert(id, at);
        if let Some(p) = self.out.moved.get_mut(&id) {
            *p = at;
        }
        if let Some(keys) = self.out.pulls.get_mut(&id) {
            keys.push((step, at));
        }
    }

    /// Сколько узлов пути корабль `id` прошёл к последнему втягиванию.
    pub(crate) fn walked(&self, id: ShipId) -> usize {
        self.hooks.iter().find(|h| h.id == id).map_or(0, |h| h.mark)
    }

    pub(crate) fn finish(mut self, plans: &BTreeMap<ShipId, Plan>, steps: usize) -> HookDay {
        for mut h in self.hooks {
            // Сдвиг остаётся, если после него корабль по пути больше не шёл.
            let last = plans
                .get(&h.id)
                .map_or(0, |p| steps.saturating_sub(h.idle).min(p.nodes.len()));
            if last == h.mark && h.shift != (0.0, 0.0) {
                self.out.shift.insert(h.id, h.shift);
            }
            self.out.idle.insert(h.id, h.idle);
            h.list.retain(|item| self.items.contains_key(item));
            self.out.lists.insert(h.id, h.list);
        }
        self.out.moved.retain(|i, _| self.items.contains_key(i));
        self.out
    }
}

impl World {
    /// Применить итог подбора: предметы звезды, трюмы, списки.
    /// Подобранные захватом предметы: товар — в трюм товаров, прочие — в трюм предметов
    /// (артефакты — к артефактам) не надетыми.
    pub(crate) fn apply_hooks(&mut self, star: StarId, day: &HookDay) {
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        let picked: Vec<u32> = day.picked.iter().map(|p| p.1).collect();
        let mut taken: Vec<(ShipId, u8, i32, u32, i32)> = Vec::new();
        let mut gear: Vec<(ShipId, GearItem)> = Vec::new();
        for (ship, item) in &day.picked {
            if let Some(i) = st.items.iter().find(|i| i.id == *item) {
                let price = st
                    .ai
                    .items
                    .iter()
                    .find(|a| a.id == i.id)
                    .map_or(0, |a| a.price);
                taken.push((*ship, i.kind, i.count, i.id, price));
                if i.kind > 7 {
                    gear.push((*ship, gear_of(i, price)));
                }
            }
        }
        st.items.retain(|i| !picked.contains(&i.id));
        st.ai.items.retain(|i| !picked.contains(&i.id));
        // Пойманный на лету дальше не летит.
        st.ai.flying.retain(|i| !picked.contains(&i.id));
        if let Some(v) = self.ai.script_landing.get_mut(&star) {
            v.retain(|i| !picked.contains(&i.id));
        }
        for (id, p) in &day.moved {
            if let Some(i) = st.items.iter_mut().find(|i| i.id == *id) {
                i.x = p.0;
                i.y = p.1;
            }
            if let Some(i) = st.ai.items.iter_mut().find(|i| i.id == *id) {
                i.x = p.0;
                i.y = p.1;
            }
        }
        // Износ крюка за каждый подобранный предмет — до переноса в трюм.
        for ship in taken.iter().map(|t| t.0).collect::<Vec<_>>() {
            self.hook_wear(ship);
        }
        let mut pickers: Vec<ShipId> = taken.iter().map(|t| t.0).collect();
        for (ship, kind, count, id, price) in taken {
            if kind <= 7
                && let Some(s) = self.ships.get_mut(&ship)
            {
                s.gear.cargo = s.gear.cargo.saturating_add(count.max(0) as u32);
                let slot = &mut s.ai.cargo[usize::from(kind)];
                slot.count = slot.count.saturating_add(count.max(0) as u32);
                // У подобранного груза в себестоимость входит цена всей стопки.
                if count > 0 {
                    slot.cost = slot.cost.saturating_add(price);
                }
                self.pickup_event(ship, id);
                self.destroyed_event(kind, "", id);
            }
        }
        let mut dressers: Vec<ShipId> = Vec::new();
        for (ship, it) in gear {
            pickers.push(ship);
            let mut it = self.ai.space_gear.remove(&it.id).unwrap_or(it);
            self.packed_master(&it, ship);
            let id = it.id;
            if self.flagship_salvage(ship, &it) {
                self.pickup_event(ship, id);
                self.destroyed_gear(&it);
                continue;
            }
            // Стопка: слить с первой годной стопкой трюма («россыпь» снимается), нет — в конец;
            // подбор (15), затем уничтожение слитой (40). «Прочность» против выстрелов (`ItemDestroy` < 0) стопка при
            // подборе теряет, снаряжение и артефакт — нет.
            if crate::countables::is_stack(it.kind) {
                it.destroy = 0;
            }
            let it = match self.stack_to_hold(ship, it) {
                Ok(merged) => {
                    self.pickup_event(ship, id);
                    if let Some(m) = merged {
                        self.destroyed_gear(&m);
                    }
                    continue;
                }
                Err(it) => *it,
            };
            if let Some(s) = self.ships.get_mut(&ship) {
                if (43..=68).contains(&it.kind) && !dressers.contains(&ship) {
                    dressers.push(ship);
                }
                put_in_hold(s, it);
                self.pickup_event(ship, id);
            }
        }
        // Подбор завершён: у кораблей ИИ, не дронов, при свободном месте < 0 —
        // раскладка, сброс (тяги разлёта генератора корабля), раскладка; места так и нет — список подбора очищается. Иначе
        // подобрано снаряжение — только раскладка. Итог записывается на шаге подбора;
        // доминаторы — без раскладки, от неё только события 45 и 44.
        pickers.sort_unstable();
        pickers.dedup();
        let mut cleared: Vec<ShipId> = Vec::new();
        for id in pickers {
            self.refresh_ship_measures(id);
            match self.overload_fix(id) {
                None => continue,
                Some(clear) => {
                    if clear {
                        cleared.push(id);
                    }
                    dressers.retain(|x| *x != id);
                }
            }
        }
        for id in dressers {
            let Some(s) = self.ships.get(&id) else {
                continue;
            };
            use crate::ai::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT};
            if s.player.is_some() || s.human || s.ai.drone.is_some() {
                continue;
            }
            if matches!(
                s.look.label,
                LABEL_RANGER | LABEL_PIRATE | LABEL_TRANSPORT | LABEL_MILITARY
            ) {
                // NPC надевает подобранное — 44 после 15.
                self.arrange_now(id);
            } else if self.wear_codes() {
                // Доминатор надевает то же, что было: в мире остаются только события.
                let s = s.clone();
                let log = gear_log(&s, crate::act_places::rewear(&s).into());
                self.wear_replay(id, &s, &log);
            }
        }
        for (id, list) in &day.lists {
            if let Some(s) = self.ships.get_mut(id) {
                s.ai.pickups = list.clone();
            }
            self.recount_gear(*id);
        }
        for id in cleared {
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.pickups.clear();
            }
        }
    }
}
