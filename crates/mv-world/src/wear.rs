use crate::ai::rng::ShipRng;
use crate::ai::view::{DEFENSE, RADAR};
use crate::model::*;
use crate::path::r24;
use crate::speed::{ENGINE, TANK};

/// Сканер.
const SCANNER: u8 = 46;
const ILL_WEAR3: usize = 10;
const ILL_WEAR2: usize = 6;
const STIM_WEAR: usize = 16;

/// Артефакт изнашивается.
pub(crate) fn art_wears(kind: u8) -> bool {
    matches!(kind, 8 | 10..=22 | 26..=34 | 39..=41)
}

/// Предмет списка снаряжения изнашивается при попадании: артефакты износа, снаряжение и орудия
/// 43…68, зонд 73.
pub(crate) fn battle_wears(kind: u8) -> bool {
    art_wears(kind) || matches!(kind, 43..=68 | 73)
}

impl World {
    /// Хрупкость предмета: `1 / max(0,001; прочность владельца)` × `Fragility`·0,01
    /// микромодуля × особого модуля × каждого доп. модуля в степени его числа (доп. модули с |f − 1| < 1e-6
    /// пропускаются). Одно и то же число — у оценки покупки и продажи, эффективности артефакта, износа, полосы
    /// прочности и надёжности поиска. Модуль ищется по хэшу, затем по номеру шаблона (место в списке с 1).
    pub(crate) fn item_fragility(&self, it: &GearItem) -> f64 {
        self.with_module_fragility(
            it,
            None,
            1.0 / self.rules.balance.economy.durability[usize::from(it.owner.min(7))].max(0.001),
            r24,
        )
    }

    /// У корпуса в карточке и HullDamageSuspectibility коэффициент расы
    /// уже учтён по классу урона. Повторно множитель износа не берём. `r24` — точность действий: в сутках 24 бита.
    pub(crate) fn with_module_fragility(
        &self,
        it: &GearItem,
        class: Option<usize>,
        mut f: f64,
        r24: fn(f64) -> f64,
    ) -> f64 {
        let list = &self.rules.shop.modules;
        let k = |m: &ModRef| {
            list.iter()
                .find(|t| t.hash == m.hash && m.hash != 0)
                .or_else(|| usize::try_from(m.index - 1).ok().and_then(|i| list.get(i)))
                .map_or(1.0, |t| {
                    if let Some(pct) = class.and_then(|i| t.fragility_by_class[i]) {
                        r24(f64::from(pct) * 0.01)
                    } else if t.fragility > 0 {
                        r24(f64::from(t.fragility) * 0.01)
                    } else {
                        1.0
                    }
                })
        };
        for m in it.mm.iter().chain(it.special.iter()) {
            f = r24(f * k(m));
        }
        for (m, n) in &it.extra {
            let x = k(m);
            if (x - 1.0).abs() >= 1e-6 {
                f = r24(f * r24(x.powi(*n)));
            }
        }
        f
    }

    pub(crate) fn battle_wear_x(&self, s: &Ship, art: bool, i: usize, x: f64) -> Option<f64> {
        let wear = &self.rules.balance.attrition;
        let it = if art {
            s.gear.artifacts.get(i)
        } else {
            s.gear.equipment.get(i)
        }?;
        if s.player.is_some() && self.cheat_immortal_tech() {
            return None;
        }
        let mut x = x;
        if s.player.is_some() || s.human {
            x *= crate::levels::linear(
                self.ai.difficulty[3],
                [wear.easy, wear.standard, wear.hard, wear.extreme],
            );
            if s.gear.full_effect(ILL_WEAR2) {
                x *= wear.sick;
            }
            if s.gear.full_effect(STIM_WEAR) {
                x *= wear.stim;
            }
        }
        let tech = crate::ai::buy::skill_of(self, s, 2);
        if tech > 0 && self.usable_by_tech(s, it) {
            x /= 1.0 + wear.tech * f64::from(tech);
        }
        x *= self.item_fragility(it);
        Some(x.max(0.0))
    }

    pub(crate) fn apply_battle_wear(&self, s: &mut Ship, art: bool, i: usize, x: f64) {
        let x = x.max(0.0);
        let military = s.look.label == crate::ai::view::LABEL_MILITARY;
        let usable = s
            .gear
            .equipment
            .iter()
            .filter(|w| crate::ai::power::weapon_usable(self, s, w))
            .count();
        let it = if art {
            s.gear.artifacts.get_mut(i)
        } else {
            s.gear.equipment.get_mut(i)
        };
        let Some(it) = it else {
            return;
        };
        it.condition -= x;
        if it.condition >= 0.0 || it.broken {
            return;
        }
        if military
            && (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind)
            && usable < self.rules.balance.hits.keep
        {
            it.condition = 1.0;
            return;
        }
        it.condition = 0.0;
        it.broken = true;
        it.target = (0, 0);
    }
}

/// Список «износа по снаряжению» ([`World::battle_gear_wear`]):; тяги
/// артефактов — здесь. Износ одного предмета не меняет список (сломанные отбираются до износа круга).
pub(crate) fn battle_gear_list(
    w: &World,
    s: &Ship,
    x: f64,
    rng: &mut ShipRng,
) -> Vec<(bool, usize, u32, f64)> {
    let wear = &w.rules.balance.attrition;
    let mut out = Vec::new();
    for (i, it) in s.gear.equipment.iter().enumerate() {
        if it.broken || !battle_wears(it.kind) {
            continue;
        }
        let k = match it.kind {
            DEFENSE if it.installed => wear.shield,
            47 if it.installed => wear.droid,
            50..=68 => wear.gun,
            _ => 1.0,
        };
        out.push((false, i, it.id, x * k));
    }
    for (i, a) in s.gear.artifacts.iter().enumerate() {
        if a.broken || !art_wears(a.kind) {
            continue;
        }
        let k = match rng.int(1, 10) {
            7 => wear.light,
            8 => wear.medium,
            9 => wear.heavy,
            10 => wear.full,
            _ => continue,
        };
        out.push((true, i, a.id, x * k));
    }
    out
}

impl World {}

/// Артефакт, который в сутки чинится до 100.
fn art_mends(kind: u8) -> bool {
    matches!(kind, 9 | 23..=25 | 35..=38)
}

/// Есть ли на корабле надетый целый артефакт, который изнашивается за сутки в космосе.
pub(crate) fn wears_artifacts(s: &Ship) -> bool {
    (s.gear.artifacts.iter()).any(|a| art_wears(a.kind) && a.installed && !a.broken)
}

/// Починка особых артефактов в общей части суток. Возвращает признак изменения для патча ИИ.
pub(crate) fn mend_artifacts(items: &mut [GearItem]) -> bool {
    let mut changed = false;
    for art in items.iter_mut().filter(|a| art_mends(a.kind)) {
        changed |= art.broken || art.condition != 100.0;
        art.condition = 100.0;
        art.broken = false;
    }
    changed
}

fn broken_artifact_key(it: &GearItem, event: &str) -> Option<String> {
    match it.kind {
        8 if !it.name.is_empty() => Some(format!("Artefacts.CustomArtefacts.{}.{event}", it.name)),
        10..=41 => Some(format!(
            "Artefacts.{}.{event}",
            crate::storage_page::ART_NAMES[usize::from(it.kind - 8)]
        )),
        _ => None,
    }
}

/// Ключ `Items.<вид>` снаряжения 43…49 для пузыря поломки.
impl World {
    /// Пузыри поломки в бою: у корабля игрока `after` — надетые предметы, которые были
    /// целы в `before` (номера предметов) и теперь сломаны: снаряжение 43…49 — `Items.<вид>.BrokenInBattle`, орудие —
    /// `Items.Weapon.BrokenInBattle` (`<Name>` — имя орудия жёлтым), артефакт 10…41 —
    /// `Artefacts.<имя вида>.BrokenInBattle`. Итог — тексты по порядку (снаряжение, потом артефакты).
    pub(crate) fn broken_in_battle(&self, before: &[u32], after: &Ship) -> Vec<String> {
        let eq = after.gear.equipment.iter().map(|i| (false, i));
        let arts = after.gear.artifacts.iter().map(|i| (true, i));
        eq.chain(arts)
            .filter(|(_, i)| i.installed && i.broken && before.contains(&i.id))
            .filter_map(|(art, i)| {
                let key = if art {
                    return self.lines_opt(&broken_artifact_key(i, "BrokenInBattle")?);
                } else if (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&i.kind)
                {
                    "Items.Weapon.BrokenInBattle".to_string()
                } else {
                    format!("Items.{}.BrokenInBattle", item_key(i.kind)?)
                };
                let t = self.lines_opt(&key)?;
                Some(t.replace("<Name>", &crate::talk::yellow(&self.item_name(i))))
            })
            .collect()
    }
}

/// Надетые целые предметы корабля (номера) — «до» для [`World::broken_in_battle`].
pub(crate) fn intact_installed(s: &Ship) -> Vec<u32> {
    s.gear
        .equipment
        .iter()
        .chain(&s.gear.artifacts)
        .filter(|i| i.installed && !i.broken)
        .map(|i| i.id)
        .collect()
}

fn item_key(kind: u8) -> Option<&'static str> {
    Some(match kind {
        43 => "FuelTanks",
        44 => "Engine",
        45 => "Radar",
        46 => "Scaner",
        47 => "RepairRobot",
        48 => "CargoHook",
        49 => "DefGenerator",
        _ => return None,
    })
}

/// Износ одного предмета мог сдвинуть список до обработки следующего.
pub(crate) fn item_index(list: &[GearItem], i: usize, id: u32) -> Option<usize> {
    if list.get(i).is_some_and(|x| x.id == id) {
        Some(i)
    } else {
        list.iter().position(|x| x.id == id)
    }
}

/// Предмет `id` на месте `i` списка, а если код скрипта сдвинул список — по номеру.
pub(crate) fn item_at(list: &mut [GearItem], i: usize, id: u32) -> Option<&mut GearItem> {
    let i = item_index(list, i, id)?;
    list.get_mut(i)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Slot {
    Eq(usize),
    Art(usize),
    /// Зонд в списке зондов игрока на орбитах.
    Sat(usize),
}

impl World {
    /// Сутки износа игрока `sid`.
    pub(crate) fn player_wear(&mut self, sid: ShipId) {
        let wear = &self.rules.balance.attrition;
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        if s.hyper || s.planet.is_some() || s.docked.is_some() {
            return;
        }
        let v = if s.gear.full_effect(ILL_WEAR3) {
            wear.day
        } else {
            1.0
        };
        let moving = matches!(
            s.order.kind,
            OrderKind::Fly
                | OrderKind::Land
                | OrderKind::Jump
                | OrderKind::TakeOff
                | OrderKind::Follow
        );
        let eq = &s.gear.equipment;
        let worn = |kind: u8| eq.iter().position(|i| i.kind == kind && i.installed);
        let mut rng = ShipRng(s.ai.rng);
        let mut loss: Vec<(Slot, u32, f64)> = Vec::new();
        if moving {
            let k = crate::econ::remap(
                self.ship_mass(s),
                wear.mass_min,
                wear.mass_max,
                1.0,
                wear.large,
            );
            let (ue, ut) = (rng.unit(), rng.unit());
            if let Some(i) = worn(ENGINE) {
                loss.push((Slot::Eq(i), eq[i].id, ue * wear.engine * k * v));
            }
            if let Some(i) = worn(TANK) {
                loss.push((Slot::Eq(i), eq[i].id, ut * wear.tank * v));
            }
        }
        for kind in [RADAR, SCANNER, DEFENSE] {
            if let Some(i) = worn(kind) {
                loss.push((Slot::Eq(i), eq[i].id, rng.unit() * wear.installed * v));
            }
        }
        let f = rng.real(wear.random_min * v, wear.random_max * v);
        for (i, a) in s.gear.artifacts.iter().enumerate() {
            if art_wears(a.kind) && a.installed && !a.broken {
                loss.push((Slot::Art(i), a.id, f));
            }
        }
        let s = self.ships.get_mut(&sid).expect("корабль есть");
        s.ai.rng = rng.0;
        mend_artifacts(&mut s.gear.artifacts);
        for (slot, id, x) in loss {
            self.queued_wear(sid, slot, id, x);
        }
        self.no_power_jump(sid);
    }

    /// Посадка игрока `sid` на необитаемую планету `p`: двигателю — `U · 15` вида «использование», одна тяга ГПСЧ корабля. Сломанный двигатель тоже её берёт, снятый — нет.
    pub(crate) fn wear_landing(&mut self, sid: ShipId, p: PlanetId) {
        if !(self.planets.get(&p)).is_some_and(|p| p.owner == crate::econ::OWNER_EMPTY) {
            return;
        }
        let top = self.rules.balance.attrition.landing;
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let eq = &s.gear.equipment;
        let Some(i) = eq.iter().position(|i| i.kind == ENGINE && i.installed) else {
            return;
        };
        let mut rng = ShipRng(s.ai.rng);
        let x = rng.unit() * top;
        s.ai.rng = rng.0;
        self.use_item_wear(sid, Slot::Eq(i), x);
    }

    fn no_power_jump(&mut self, sid: ShipId) {
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        if s.order.kind != OrderKind::Jump {
            return;
        }
        let Some(e) = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == ENGINE && i.installed)
        else {
            return;
        };
        if !e.broken {
            return;
        }
        let range = match (self.fuel_reach(s), self.engine_jump_range(s)) {
            (Some(f), Some(r)) if self.usable_by_tech(s, e) => f.min(r),
            _ => 0,
        };
        let (Some(a), Some(b)) = (self.stars.get(&s.star), self.stars.get(&s.order.obj)) else {
            return;
        };
        let d = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
        if range >= crate::speed::round_even(d) as i64 {
            return;
        }
        let star = b.name.clone();
        self.jump_fails(sid, "Items.Engine.NoPowerJump", &star);
    }

    /// Игроку в обычном космосе с приказом прыжка не хватает топлива: меньше `round(расстояние)`. Без надетого бака приказ снят ещё при смене снаряжения.
    pub(crate) fn fuel_short(&self, s: &Ship) -> bool {
        s.order.kind == OrderKind::Jump
            && self.is_player_ship(s)
            && crate::targets::in_space(s)
            && (self.star_dist(s.star, s.order.obj).zip(self.fuel_reach(s)))
                .is_some_and(|(d, fuel)| fuel < crate::speed::round_even(d) as i64)
    }

    /// «Не хватает топлива для прыжка»: после построения путей суток — полёт к точке `at`
    /// этого пути ([`World::fuel_holds_departures`]), сразу после утечки бака — к точке прошлого построения.
    pub(crate) fn no_fuel_jump(&mut self, sid: ShipId, at: Option<(f64, f64)>) {
        let Some(s) = self.ships.get(&sid).filter(|s| self.fuel_short(s)) else {
            return;
        };
        let star = self
            .stars
            .get(&s.order.obj)
            .map_or_else(String::new, |z| z.name.clone());
        if let Some(at) = at
            && let Some(s) = (self.ships.get_mut(&sid)).filter(|s| s.ai.script_absolute == 0)
        {
            (s.order.x, s.order.y) = at;
        }
        self.jump_fails(sid, "Items.FuelTanks.NoFuelJump", &star);
    }

    /// Прыжок не выйдет: пузырь вида 8 и «полёт в точку» к прежней точке ухода. Под замком скрипта приказ остаётся:
    /// корабль уйдёт в гипер и без нужного топлива, бак станет 0; при скорости не больше 0 приказ снимается.
    fn jump_fails(&mut self, sid: ShipId, key: &str, star: &str) {
        if let Some(t) = self.lines_opt(key) {
            let t = t.replace("<Star>", &crate::talk::yellow(star));
            self.trouble_message(sid, t);
        }
        if let Some(s) = (self.ships.get_mut(&sid)).filter(|s| s.ai.script_absolute == 0) {
            s.order = if s.speed > 0.0 {
                Order::fly(s.order.x, s.order.y)
            } else {
                Order::none().keeping_point(&s.order)
            };
        }
    }

    /// Износ «использование» зонда `i` списка игрока на орбитах (Б4) — общее правило.
    pub(crate) fn probe_wear(&mut self, sid: ShipId, i: usize, x: f64) {
        self.use_item_wear(sid, Slot::Sat(i), x);
    }

    /// Износ грузового крюка за один подобранный предмет: у любого корабля с надетым крюком,
    /// общее правило «использование» с `x = 3`, тяг нет.
    pub(crate) fn hook_wear(&mut self, sid: ShipId) {
        let Some(i) = self.ships.get(&sid).and_then(|s| {
            s.gear
                .equipment
                .iter()
                .position(|i| i.kind == crate::ai::view::HOOK && i.installed)
        }) else {
            return;
        };
        let x = self.rules.balance.attrition.hook;
        self.use_item_wear(sid, Slot::Eq(i), x);
    }

    pub(crate) fn wear_engine(&mut self, sid: ShipId, x: f64) {
        let engine =
            |s: &Ship| (s.gear.equipment.iter()).position(|i| i.kind == ENGINE && i.installed);
        if let Some(i) = self.ships.get(&sid).and_then(engine) {
            self.use_item_wear(sid, Slot::Eq(i), x);
        }
    }

    pub(crate) fn wear_artifacts(&mut self, sid: ShipId, x: f64) {
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let worn: Vec<_> = (s.gear.artifacts.iter().enumerate())
            .filter(|(_, a)| art_wears(a.kind) && a.installed && !a.broken)
            .map(|(i, a)| (i, a.id))
            .collect();
        for (i, id) in worn {
            self.queued_wear(sid, Slot::Art(i), id, x);
        }
    }

    fn queued_wear(&mut self, sid: ShipId, slot: Slot, id: u32, x: f64) {
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let current = match slot {
            Slot::Eq(i) => item_index(&s.gear.equipment, i, id).map(Slot::Eq),
            Slot::Art(i) => item_index(&s.gear.artifacts, i, id).map(Slot::Art),
            Slot::Sat(i) => item_index(&s.ai.satellites, i, id).map(Slot::Sat),
        };
        if let Some(slot) = current {
            self.use_item_wear(sid, slot, x);
        }
    }

    /// Общее правило износа предмета, вид износа «использование»: множители сложности, болезни и стимулятора
    /// — только у игрока.
    fn use_item_wear(&mut self, sid: ShipId, slot: Slot, x: f64) {
        let wear = &self.rules.balance.attrition;
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let player = s.player.is_some() || s.human;
        let it = match slot {
            Slot::Eq(i) => s.gear.equipment.get(i),
            Slot::Art(i) => s.gear.artifacts.get(i).filter(|a| art_wears(a.kind)),
            Slot::Sat(i) => s.ai.satellites.get(i),
        };
        let Some(it) = it.filter(|it| it.condition >= -wear.broken) else {
            return;
        };
        // Чит «бессмертная техника»: у игрока износа нет, тяги сделаны.
        if player && self.cheat_immortal_tech() {
            return;
        }
        let mut x = x;
        if player {
            x *= crate::levels::linear(
                self.ai.difficulty[3],
                [wear.easy, wear.standard, wear.hard, wear.extreme],
            );
            if s.gear.full_effect(ILL_WEAR2) {
                x *= wear.sick;
            }
            if s.gear.full_effect(STIM_WEAR) {
                x *= wear.stim;
            }
        }
        let tech = crate::ai::buy::skill_of(self, s, 2);
        if tech > 0 && self.usable_by_tech(s, it) {
            x /= 1.0 + wear.tech * f64::from(tech);
        }
        x *= self.item_fragility(it);
        self.finish_item_use(sid, slot, it.id, x);
    }

    /// Пункты 6…8: после скрипта ищем предмет заново по номеру и сообщаем игроку о поломке.
    pub(crate) fn finish_item_use(&mut self, sid: ShipId, slot: Slot, id: u32, x: f64) {
        let x = self
            .wear_event(sid, crate::scripts::events::ON_REDUCE_EQ_USE, id, x)
            .max(0.0);
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let player = s.player.is_some() || s.human;
        let (list, i) = match slot {
            Slot::Eq(i) => (&mut s.gear.equipment, i),
            Slot::Art(i) => (&mut s.gear.artifacts, i),
            Slot::Sat(i) => (&mut s.ai.satellites, i),
        };
        let Some(it) = item_at(list, i, id) else {
            return;
        };
        it.condition -= x;
        if it.condition >= 0.0 || it.broken {
            return;
        }
        it.broken = true;
        it.target = (0, 0);
        // Зонд на орбите не надет. Его поломка также меняет сводку склада, даже без новых открытий.
        if !player {
            return;
        }
        if matches!(slot, Slot::Sat(_)) {
            if let Some(pid) = it.satellite.map(|t| t.planet).filter(|&id| id != 0) {
                let probe = it.clone();
                if let (Some(text), Some(planet)) = (
                    self.lines_opt("Items.Satellite.BrokenInUse"),
                    self.planets.get(&pid),
                ) {
                    let text = text
                        .replace("<Planet>", &crate::talk::yellow(&planet.name))
                        .replace("<Name>", &crate::talk::yellow(&self.item_name(&probe)));
                    self.trouble_message(sid, text);
                }
                self.rebuild_storage(sid);
            }
            return;
        }
        // Пузырь вида 8 появляется при поломке надетого предмета.
        let key = match slot {
            Slot::Eq(_) if it.installed => {
                item_key(it.kind).map(|k| format!("Items.{k}.BrokenInUse"))
            }
            Slot::Art(_) if it.installed => broken_artifact_key(it, "BrokenInUse"),
            _ => None,
        };
        if let Some(text) = key.and_then(|k| self.lines_opt(&k)) {
            self.trouble_message(sid, text);
        }
    }
}
