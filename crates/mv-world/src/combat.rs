mod fire_weapon;
mod moved;
pub(crate) use fire_weapon::{FireFrame, Way};
pub(crate) use moved::order_patches;

use crate::ai::buy::{self, NO_DELTA, Shot};
use crate::ai::power::{armor_of, defense_k_of, hull_susceptibility};
use crate::ai::relation::relation;
use crate::ai::rng::ShipRng;
use crate::ai::view::{LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, OWNER_DOMINATORS, View};
use crate::asteroid::{Asteroid, DayEnv, PlanetCircle, RockDay};
use crate::combat_events::{iref, mark, mref, none, sref, star_ref, weapon_marks};
use crate::custom_weapons::gun_modules;
use crate::death::{Dropped, Kill};
use crate::look::SpaceItem;
use crate::missiles::TARGET_MISSILE;
use crate::model::*;
use crate::path::r24;
use crate::plan::{End, Plan};
use crate::scripts::events::{
    Fire, ON_DEALING_DAMAGE, ON_DEALING_FATAL_DAMAGE, ON_DEALING_KAMIKAZE_DAMAGE, ON_DEATH,
    ON_GETTING_WEAPON_HIT, ON_REDUCE_EQ_FORCE, ON_TAKING_DAMAGE, ON_TAKING_DAMAGE_EN,
    ON_WEAPON_SHOT, ON_WEAPON_SHOT2,
};
use crate::speed::{ENGINE, HULL, WEAPON_FIRST, WEAPON_LAST, lerp_clamped, round_even};
use crate::targets::{TARGET_ITEM, TARGET_ROCK, TARGET_SHIP, in_space};
use mv_film::{AsteroidTrack, EventKind, ShotEffect};
use std::collections::{BTreeMap, BTreeSet};

/// Артефакты стрелка над `y`, по порядку: «защита в энергию» (26) — надет генератор
/// защиты, орудие Energy: `y · (1 + (f(n) − 1)·A)`, `n` — надетые орудия стрелка с меткой Energy (с модулями),
/// `f(n) = remap(n; 1, 5; Up + у·UpEx, Min + у·MinEx)`; «энергетический импульс» (27) — орудие Energy, на каждый `U`
/// генератора цели, при `U < Chance` `y · (1,3 + у·0,3)`; «осколки» (29) — осколочное орудие, на каждый
/// `y · (1,2 + у·0,2)`. Метки замедления артефакта (30) — [`decelerate_marks`]. `у` — усиление самим стреляющим
/// орудием `gun`.
pub(crate) fn shooter_artifacts(
    w: &World,
    a: &Ship,
    gun: Option<&GearItem>,
    bits: u32,
    y: f64,
    rng: &mut ShipRng,
) -> f64 {
    let mut y = y;
    let factor =
        |kind, base, extra| w.art_value(gun.is_some_and(|g| w.amplifies(g, kind)), base, extra);
    if bits & mark::ENERGY != 0 {
        let arts = w.active_artifacts(a, 26);
        let def = a.gear.equipment.iter().any(|i| i.kind == 49 && i.installed);
        if arts > 0 && def {
            let n = a
                .gear
                .equipment
                .iter()
                .filter(|i| i.installed && (WEAPON_FIRST..=WEAPON_LAST).contains(&i.kind))
                .filter(|i| w.gun_marks(i) & mark::ENERGY != 0)
                .count() as f64;
            let up = factor(26, ("kArtDefToEnergyUp", 1.6), ("kArtDefToEnergyUpEx", 0.6));
            let min = factor(
                26,
                ("kArtDefToEnergyMin", 1.1),
                ("kArtDefToEnergyMinEx", 0.1),
            );
            let f = lerp_clamped(n, 1.0, up, 5.0, min);
            y = r24(y * r24(1.0 + r24(r24(f - 1.0) * arts as f64)));
        }
        let pulse = w.active_artifacts(a, 27);
        if pulse > 0 {
            let chance = w.artifact_number(("kArtEnergyPulseChance", 0.3));
            let k = factor(27, ("kArtEnergyPulse", 1.3), ("kArtEnergyPulseEx", 0.3));
            for _ in 0..pulse {
                if rng.unit() < chance {
                    y = r24(y * k);
                }
            }
        }
    }
    if bits & mark::SPLINTER != 0 {
        let n = w.active_artifacts(a, 29);
        if n > 0 {
            let k = factor(29, ("kArtSplinter", 1.2), ("kArtSplinterEx", 0.2));
            for _ in 0..n {
                y = r24(y * k);
            }
        }
    }
    y
}

/// Игрок с действующей болезнью 7, 8 или 10: урон его попаданий — на `U`.
fn shaky(s: &Ship) -> bool {
    (s.human || s.player.is_some()) && [7, 8, 10].iter().any(|&n| s.gear.full_effect(n))
}

/// Урон годного орудия корабля до окна навыков, общий для боя и ShipAverageDamage.
pub(crate) fn damage_bounds(w: &World, a: &Ship, it: &GearItem) -> (i32, i32) {
    let marks = buy::weapon_of(w, it).map_or(0, |x| x.2);
    let max = (buy::worn_top_damage(w, a, it).round_ties_even() as i32).max(it.dmg_min);
    let min = if marks & NO_DELTA != 0 {
        max
    } else {
        it.dmg_min.min(max)
    };

    (min, max)
}

/// Число атак орудия: `AttackCount` вида (у своего орудия — его запись) плюс `bonAttacks` особого,
/// обычного и дополнительных модулей, как есть, без поправки акрина; не меньше 1.
pub(crate) fn weapon_attacks(w: &World, it: &GearItem) -> i64 {
    let base = if it.kind == crate::custom_weapons::KIND {
        w.custom_of(it).map_or(1, |cw| i64::from(cw.attacks))
    } else {
        w.cfg_lang
            .get(&format!(
                "Items.Weapon.Stats.{}.AttackCount",
                it.kind.saturating_sub(49)
            ))
            .and_then(|v| v.parse::<u8>().ok())
            .map_or(1, i64::from)
    };
    // Модули приходят и из присланного файла: без предела одно число заводило миллиарды выстрелов.
    (base + w.modules_sum(it, "bonAttacks")).clamp(1, ATTACKS_MAX)
}

const ATTACKS_MAX: i64 = 255;
const SHIP_ATTACKS_MAX: i32 = 20;

/// Метки замедления от артефакта «сбой» (вид 30) осколочного орудия: при `A ≥ 1` — DecelerateA, при
/// усилении или `A ≥ 2` — ещё DecelerateAEx.
pub(crate) fn decelerate_marks(w: &World, a: &Ship, gun: &GearItem, bits: u32) -> u32 {
    if bits & mark::SPLINTER == 0 {
        return 0;
    }
    let n = w.active_artifacts(a, 30);
    if n == 0 {
        return 0;
    }
    mark::DECELERATE_A
        | if n >= 2 || w.amplifies(gun, 30) {
            mark::DECELERATE_AEX
        } else {
            0
        }
}

/// Скорость выстрела видов 50…67.
const SHOT_SPEED: [f64; 18] = [
    65.0, 60.0, 80.0, 0.0, 85.0, 90.0, 75.0, 70.0, 50.0, 55.0, 95.0, 100.0, 40.0, 45.0, 5.0, 50.0,
    70.0, 0.0,
];

/// Радиус второго урона видов 50…67.
const SECOND_RADIUS: [f64; 18] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 100.0, 100.0, 0.0, 200.0, 0.0, 0.0, 100.0, 0.0, 0.0,
    0.0,
];

/// «Прочность» предметов по владельцу 0…7: хрупкость предмета — `1 / Дур`.
pub(crate) const DURABILITY: [f64; 8] = [0.7, 0.9, 1.0, 1.15, 1.3, 1.0, 1.0, 1.0];

/// Итог боя звезды за сутки.
#[derive(Clone, Debug, Default)]
pub struct CombatDay {
    /// Правки кодов действий у кораблей боя вне полей боя (`combat_events.rs`): ложатся на мир до полей боя.
    pub patches: Vec<(ShipId, Vec<crate::combat_events::Patch>)>,
    /// Новые пути по ShipConnect с уже пройденной частью суток.
    pub(crate) reconnected: BTreeMap<ShipId, Plan>,
    /// Пути кораблей, вставших посреди суток: перегруз после подбора, гибель цели стыковки.
    pub(crate) halted: BTreeMap<ShipId, Plan>,
    /// Изменённые корабли (снаряжение, генератор, «враг», отношения).
    pub ships: BTreeMap<ShipId, Ship>,
    /// Попадания по порядку.
    pub shots: Vec<Hit>,
    /// Урон кораблям по порядку, кроме ударов астероидов: корабль и его прочность сразу после — пересчёт показателей
    /// ([`World::refresh_combat_measures`]).
    pub(crate) struck: Vec<(ShipId, i32)>,
    /// Погибшие и шаг гибели.
    pub dead: Vec<(ShipId, usize)>,
    /// Все, кто за сутки погиб, по порядку первой гибели — и те, кого потом оживило попадание с меткой `NonLethal`: выпавшее, награды и отношения той гибели остаются.
    pub(crate) fell: Vec<ShipId>,
    /// Куски узлов, оставшиеся в трюме доминатора с запретом сброса: корабль и предмет.
    pub(crate) kept_nodes: Vec<(ShipId, GearItem)>,
    /// Погибшие от попадания: только их гибель сразу пересчитывает сторону звезды.
    pub hit_dead: Vec<ShipId>,
    /// Погибшие от `DealDamageToShip` без предмета-источника: взрыв в плёнку пишет сам мод (`ShowEffect`), функция его не
    /// рисует.
    pub(crate) quiet: BTreeSet<ShipId>,
    /// Отношения планет к рейнджерам: планета, место рейнджера в списке, сдвиг.
    pub planet_rel: Vec<(PlanetId, usize, i32)>,
    /// Выпавшие предметы.
    pub drops: Vec<Dropped>,
    /// Начало полёта предметов скрипта. Сами предметы уже в звезде.
    pub script_drops: Vec<(usize, mv_film::EventKind)>,
    /// Вид и запись каждого из них.
    pub(crate) thrown: Vec<(crate::look::SpaceItem, GearItem)>,
    /// Убийства — для отношений.
    pub kills: Vec<Kill>,
    /// Счётчик «следующий id предмета» после боя.
    pub next_item: u32,
    /// Генератор галактики после боя.
    pub galaxy_rng: u32,
    /// Астероиды и генератор звезды после суток; `None` — астероидов нет.
    pub rocks: Option<(Vec<Asteroid>, u32)>,
    /// Пути астероидов для плёнки.
    pub rock_tracks: Vec<AsteroidTrack>,
    /// Прочие события плёнки с шагом: удары астероидов, их уничтожение, жар звезды.
    pub events: Vec<(usize, EventKind)>,
    /// Уничтоженные предметы звезды.
    pub items_gone: Vec<u32>,
    /// Прибавка топлива в бак от жара звезды.
    pub refuel: Vec<(ShipId, u32)>,
    /// Деньги игроку за сбитый астероид.
    pub money: Vec<(ShipId, i64)>,
    /// Снаряды звезды после суток, их пути для плёнки и счётчик номеров снарядов.
    pub missiles: Vec<crate::missile::Missile>,
    pub missile_tracks: Vec<mv_film::MissileTrack>,
    pub next_missile: u32,
    /// Перехватчики суток: пары «цель — источник» по порядку.
    pub swarm: Vec<(ShipId, ShipId)>,
    pub camera: Vec<mv_film::CameraEvent>,
    /// События галактики суток боя — в журнал по порядку.
    pub galaxy_events: Vec<crate::aidata::GalaxyEvent>,
    /// Доминаторы, убитые игроками (убийца, вид, размер корпуса жертвы), по порядку — программы-награды военной базы.
    pub dom_kills: Vec<(ShipId, u8, i32)>,
    /// «Игрок сбил астероид»: игрок, ключ текста, полное имя планеты, деньги (у удачи) —
    /// пузырь вида 0 с ключом `AsteroidKill`.
    pub rock_news: Vec<(ShipId, String, String, Option<i64>)>,
    /// Позорные награды игрокам за бой: игрок, ключ пузыря, номер награды.
    pub bad_rewards: Vec<(ShipId, String, u8)>,
    /// Погибшие напарники и дроны игроков: игрок, погибший, ключ текста.
    pub lost_companions: Vec<(ShipId, ShipId, &'static str)>,
    /// Пузыри поломки надетого снаряжения игрока в бою: игрок, текст — пузырь вида 8.
    pub broken: Vec<(ShipId, String)>,
    /// Раскрытия серий маскировки игроков за бой, по порядку.
    pub reveals: Vec<crate::cloak::Reveal>,
    /// Достижения за бой, по порядку: игрок, ключ, прибавка «профиль +» (`0` — разовое) —
    /// убийства по виду жертвы и по орудию, `SCRATCHDAMAGE`.
    pub ach: Vec<(ShipId, &'static str, u32)>,
    /// Поля статистики достижений игрокам за бой: астероиды, сгоревшие у звезды, высосанный корпус.
    pub ach_stats: Vec<(ShipId, crate::achievements::Stat, u32)>,
    /// Убитые бомбой игрока за сутки звезды: игрок → число.
    pub bomb_kills: BTreeMap<ShipId, u32>,
    /// `BERTORSLAYER`: игрок и его счётчик побед над доминаторами вида 6 в миг засчитанного
    /// убийства.
    pub bertor: Vec<(ShipId, u32)>,
    /// Чьей стороны цвет числа у попадания с этим номером в [`Self::shots`]:
    /// корабль, 0 — числа нет. Нет записи — цвет цели.
    pub tints: BTreeMap<usize, ShipId>,
    /// Доминаторы, чья вспышка ауры за сутки уже показана.
    pub(crate) aura_shown: BTreeSet<ShipId>,
}

impl CombatDay {
    /// Вспышка ауры «Бертора» на Блазере (0) или Келлере (1) — раз в сутки на корабль.
    pub(crate) fn aura(&mut self, ship: ShipId, palette: u8, k: usize) {
        if self.aura_shown.insert(ship) {
            self.events
                .push((k, EventKind::AuraEffect { ship, palette }));
        }
    }
}

/// Одно попадание для плёнки: эффект от `from` к `to` на шаге `step`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub step: usize,
    pub from: ShipId,
    pub to: ShipId,
    /// Цель: корабль, астероид, предмет (`mv_film::TO_SHIP` …).
    pub to_kind: u8,
    pub effect: ShotEffect,
    pub palette: u16,
    /// Урон корпусу; отрицательный — восстановление стрелка (высасывание).
    pub damage: i32,
    pub killed: bool,
    pub sound: bool,
}

/// Как рисовать следующее попадание: источник эффекта, блок, палитра, звук.
#[derive(Clone, Copy)]
pub(crate) struct Vis {
    pub(crate) from: ShipId,
    pub(crate) effect: ShotEffect,
    pub(crate) palette: u16,
    pub(crate) sound: bool,
}

/// Орудие выстрела: обычное и своё орудие модов — в одном виде.
pub(crate) struct Gun {
    /// Дальность.
    pub(crate) range: f64,
    pub(crate) palette: u16,
    /// Номер орудия-предмета.
    pub(crate) item: u32,
    /// Вид выстрела.
    pub(crate) shot: Shot,
    /// Энергетическое: площадь сбивает соседние снаряды.
    pub(crate) energy: bool,
    /// Радиус второго урона.
    pub(crate) radius2: f64,
    /// Коэффициент добычи минералов `K`.
    pub(crate) mining: f64,
    /// Рисунки выстрела и побочного попадания.
    pub(crate) looks: [ShotEffect; 2],
}

impl Gun {
    pub(crate) fn new(w: &World, it: &GearItem, range: f64) -> Self {
        Self {
            range,
            palette: w.weapon_palette(it.kind, &it.name, it.special.as_ref()),
            item: it.id,
            shot: buy::weapon_of(w, it).map_or(Shot::Normal, |x| x.0),
            energy: w.gun_class_marks(it) & mark::ENERGY != 0,
            radius2: gun_param(w, it.kind, &it.name, "SecondaryDamageRadius"),
            mining: w.mining_factor(it.kind, &it.name),
            looks: w.weapon_looks(it),
        }
    }
}

/// Окно урона для расчёта значения: вид орудия, мин., макс. и метки сверх вида ([`World::weapon_mods`]).
pub(crate) struct Arms<'m> {
    pub(crate) kind: u8,
    pub(crate) min: i32,
    pub(crate) max: i32,
    pub(crate) mods: &'m str,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Marks {
    pub(crate) slows: i32,
    pub(crate) reduce: bool,
    pub(crate) scan: bool,
    pub(crate) tags: u8,
    pub(crate) raw: i32,
    /// Метки попадания битами (`combat_events.rs`, [`crate::combat_events::mark`]).
    pub(crate) bits: u32,
    /// Источник урона — снаряд (номер), 0 — нет.
    pub(crate) missile: u32,
}

/// Метка шока (вид орудия 17 или модуль `Shock`).
pub(crate) const T_SHOCK: u8 = 1;
/// Метка кислоты (вид 16 или модуль `Acid`).
pub(crate) const T_ACID: u8 = 2;
/// Метка магнита (вид 18 или модуль `Magnetic`).
pub(crate) const T_MAGNET: u8 = 4;
/// Сканерные метки BlockWeapon и BlockDroid (модули).
pub(crate) const T_BLOCK_W: u8 = 8;
pub(crate) const T_BLOCK_D: u8 = 16;
/// Сканерная метка DropCargo (модуль): сброс груза цели при `U > 0,95`.
pub(crate) const T_DROP_CARGO: u8 = 32;
/// Сканерная метка MoreDrop (модуль): у смертельного попадания — больше снаряжения с погибшего.
pub(crate) const T_MORE_DROP: u8 = 64;

/// Вид доминатора «Клиг».
const KLIG: u8 = 7;

/// Событие плана: шаг, стрелок, слот орудия.
pub(crate) struct Ev {
    pub(crate) step: usize,
    pub(crate) ship: ShipId,
    pub(crate) slot: usize,
    pub(crate) weapon: u32,
}

/// Код износа или подбора мог переставить вещь или вовсе её убрать.
fn gear_slot(s: &Ship, slot: usize, id: u32) -> Option<usize> {
    let items = &s.gear.equipment;
    if items.get(slot).is_some_and(|it| it.id == id) {
        Some(slot)
    } else {
        items.iter().position(|it| it.id == id)
    }
}

/// Параметр вида орудия `kind` (`Weapon.<kind − 49>.<key>` в правилах) или запасное значение таблицы.
pub(crate) fn weapon_param(w: &World, kind: u8, key: &str, table: &[f64; 18]) -> f64 {
    table_param(&w.rules.shop, kind, key, table)
}

/// Число боя орудия вида `kind` с именем `name` (предмет или ракета): у своего орудия — поле описания, у обычного —
/// [`stock_param`].
pub(crate) fn gun_param(w: &World, kind: u8, name: &str, key: &str) -> f64 {
    match w.custom_named(kind, name) {
        Some(c) => c.param(key),
        None => stock_param(&w.rules.shop, kind, key),
    }
}

/// Число боя обычного орудия `kind`: из правил, без них — таблица движка.
pub(crate) fn stock_param(t: &crate::shopdata::ShopTables, kind: u8, key: &str) -> f64 {
    let table = match key {
        "Speed" => &SHOT_SPEED,
        "SecondaryDamageRadius" => &SECOND_RADIUS,
        "MissileRadius" => &crate::missiles::LIFE_RADIUS,
        "MissileMinSpeed" => &crate::missiles::MIN_SPEED,
        "MissileMaxSpeed" => &crate::missiles::MAX_SPEED,
        "MissileChanceToBeHit" => &crate::missiles::HIT_CHANCE,
        _ => &[0.0; 18],
    };
    table_param(t, kind, key, table)
}

fn table_param(t: &crate::shopdata::ShopTables, kind: u8, key: &str, table: &[f64; 18]) -> f64 {
    let k = usize::from(kind.saturating_sub(WEAPON_FIRST)).min(17);
    t.item_levels
        .get(&format!("Weapon.{}.{key}", k + 1))
        .and_then(|v| v.first())
        .copied()
        .unwrap_or(table[k])
}

pub fn shot_step(speed: f64, steps: usize) -> usize {
    use crate::path::r24;
    let off = if steps >= 200 { 30 } else { 1 };
    let z = r24(1.0 - r24(speed.clamp(0.0, 100.0) * 0.01));
    r24(z * steps.saturating_sub(off) as f64).round_ties_even() as usize
}

/// Множитель попадания босса по не-доминатору.
fn boss_hit_multiplier(w: &World, a: Option<&Ship>, b: &Ship) -> f64 {
    if dominator(b) || a.is_none_or(|s| !w.ai.bosses.contains(&s.id)) {
        return 1.0;
    }
    boss_attack_multiplier(w)
}

/// Множитель босса для боя и сводки ракеты.
pub(crate) fn boss_attack_multiplier(w: &World) -> f64 {
    let level = w.effective_level().max(0);
    let band = (level / 8).min(2);
    let t = f64::from(level - band * 8) / 8.0;
    let c = &w.rules.balance.combat;
    let levels = [c.boss_level0, c.boss_level8, c.boss_level16, c.boss_level24];
    let left = levels[band as usize];
    let right = levels[band as usize + 1];
    c.boss_attack * (left + t * (right - left))
}

/// Класс урона по меткам попадания: 1 ракеты, 2 осколки, иначе 0 энергия (строки таблиц хрупкости).
pub(crate) fn marks_class(bits: u32) -> usize {
    if bits & mark::MISSILE != 0 {
        1
    } else if bits & mark::SPLINTER != 0 {
        2
    } else {
        0
    }
}

/// Защитные артефакты цели — надетые и не сломанные: от
/// энергетического оружия (вид 28, `t_ArtEnergyDef`) — `U` цели на каждый, при `U < 0,3` урон 0 и дальше артефакты не
/// проверяются; от ракет (вид 31, `t_ArtMissileDef`) — `v / (1 + F[0,1; 0,4])` на каждый; осколкам — нет. «Усиление»
/// артефакта удваивает шанс защиты от энергии и добавку делителя ракет.
pub(crate) fn target_artifacts(
    w: &World,
    b: &Ship,
    class: usize,
    mut v: f64,
    rng: &mut ShipRng,
) -> f64 {
    let kind = match class {
        0 => ART_ENERGY_DEF,
        1 => ART_MISSILE_DEF,
        _ => return v,
    };
    let n = w.active_artifacts(b, kind);
    if n == 0 {
        return v;
    }
    let scale = 1.0 + f64::from(u8::from(w.art_amplified(b, kind)));
    for _ in 0..n {
        if class == 0 {
            if rng.unit() < w.rules.balance.combat.energy_block * scale {
                return 0.0;
            }
        } else {
            let f = rng.real(
                w.rules.balance.combat.missile_min,
                w.rules.balance.combat.missile_max,
            );
            v = r24(v / r24(1.0 + r24(f * scale)));
        }
    }
    v
}

/// Артефакты защиты от энергетического оружия и от ракет.
const ART_ENERGY_DEF: u8 = 28;
const ART_MISSILE_DEF: u8 = 31;

/// Округление к ближайшему, половина к чётному.
pub(crate) fn rd(x: f64) -> i32 {
    round_even(x) as i32
}

/// Окно значения урона: `d` — меткость стрелка минус манёвренность цели.
pub fn damage_window(d: i32, min: i32, max: i32) -> (i32, i32) {
    let d = d.clamp(-6, 6);
    let step = f64::from(max - min) / 12.0;
    let spread = rd(f64::from(6 - d.abs()) * step);
    let center = rd(lerp_clamped(
        f64::from(d),
        -6.0,
        f64::from(min),
        6.0,
        f64::from(max),
    ));
    ((center - spread).max(min), (center + spread).min(max))
}

/// Хрупкость корпуса корабля для класса урона с множителем серии.
/// Поглощение импульсными щитами: `I[0, 100]` цели больше `К · 100`.
fn absorbed(kdef: f64, rng: &mut ShipRng) -> bool {
    f64::from(rng.int(0, 100)) > kdef * 100.0
}

fn hull_fragility(w: &World, s: &Ship, class: usize) -> f64 {
    s.gear
        .equipment
        .iter()
        .find(|i| i.kind == HULL)
        .map_or(1.0, |h| hull_susceptibility(w, h, class))
}

/// Доминатор по виду корабля: владелец любой — у клисан ShuKlissan он 6. Подвид и серия
/// бывают только у этого вида.
pub(crate) fn dominator(s: &Ship) -> bool {
    s.look.dominator.is_some()
}

/// Серия доминатора по виду корабля ([`dominator`]).
pub(crate) fn series_of(s: &Ship) -> Option<u8> {
    s.look.dominator.map(|d| d.1)
}

/// Серия корабля владельца 5 — где игра смотрит владельца.
pub(crate) fn dom_series(s: &Ship) -> Option<u8> {
    (s.owner == OWNER_DOMINATORS)
        .then(|| s.look.dominator.map(|d| d.1))
        .flatten()
}

/// Поля, которые меняет бой: прочность, мощность двигателя, состояние, поломка и цель предметов, трюм, генератор, «враг», отношения, давление набега. Списки предметов меняются
/// только у погибших (выпадение), а их убирает конец суток.
fn copy_fight(s: &mut Ship, c: &Ship) {
    for (i, it) in s.gear.equipment.iter_mut().enumerate() {
        // Обычно предмет на своём месте; код боя мог поменять порядок. Без номера — только по месту.
        let same = |x: &&GearItem| x.id == it.id && x.kind == it.kind;
        let gear = &c.gear.equipment;
        let Some(x) =
            (gear.get(i).filter(same)).or_else(|| gear.iter().find(same).filter(|x| x.id != 0))
        else {
            continue;
        };
        it.hp = x.hp;
        it.out = x.out;
        it.condition = x.condition;
        it.broken = x.broken;
        it.target = x.target;
        it.ammo = x.ammo;
        // Расход энергии флагмана на перехватчиков.
        if let (Some(a), Some(b)) = (&mut it.capital, &x.capital) {
            a.energy = b.energy;
        }
    }
    // Код боя мог поменять состав артефактов или их порядок.
    for it in &mut s.gear.artifacts {
        if let Some(x) = c
            .gear
            .artifacts
            .iter()
            .find(|x| x.id == it.id && x.kind == it.kind)
        {
            it.condition = x.condition;
            it.broken = x.broken;
        }
    }
    s.ai.rng = c.ai.rng;
    s.ai.cargo = c.ai.cargo;
    s.ai.dropped.clone_from(&c.ai.dropped);
    s.gear.cargo = c.gear.cargo;
    // Деньги пиратской лицензии за убитых военных.
    let paid = crate::aidata::LICENSE_MONEY;
    s.ai.policies[paid] = c.ai.policies[paid];
    // Заходы перехватчиков и их источник.
    s.ai.swarm = c.ai.swarm;
    s.ai.swarm_paid = c.ai.swarm_paid;
    s.ai.enemy = c.ai.enemy;
    s.ai.pressure = c.ai.pressure;
    s.ai.relations = c.ai.relations.clone();
    s.ai.system_wins = c.ai.system_wins;
    s.ai.wins = c.ai.wins;
    // Награды за убийство (`death.rs` `rewards`): очки звания и пиратские, опыт, активность карьеры, победы игрока над
    // доминаторами по видам.
    s.ai.rank_points = c.ai.rank_points;
    s.ai.pirate_points = c.ai.pirate_points;
    s.ai.exp = c.ai.exp;
    s.ai.free_exp = c.ai.free_exp;
    s.ai.exp_src = c.ai.exp_src;
    s.ai.activity = c.ai.activity;
    s.ai.dom_wins = c.ai.dom_wins;
    // Счётчик «царапин» цели.
    s.ai.scratches = c.ai.scratches;
    // Позорные награды.
    s.ai.rewards = c.ai.rewards.clone();
    s.ai.rewards_visible = c.ai.rewards_visible;
    // Боевые состояния.
    s.ai.effects = c.ai.effects.clone();
}

impl World {
    /// Все метки попадания орудия: вида или описания и модулей.
    pub(crate) fn gun_marks(&self, it: &GearItem) -> u32 {
        let mods = self.weapon_mods(it.kind, &it.name, gun_modules(it));
        weapon_marks(&self.rules.shop.guns, it.kind, &mods)
    }

    /// Ракетное орудие, обычное или своё.
    pub fn missile_gun(&self, it: &GearItem) -> bool {
        buy::weapon_of(self, it).is_some_and(|x| x.0.missile())
    }

    /// Дальность орудия: `D = дальность предмета + бонус 12 корабля и добавочных модулей орудия`; у ракетного орудия ещё
    /// дальность ракеты вида `R` (`MissileRadius`) и радар `Р` ([`World::radar_dist`]): босс и станция — `max(D, R)`,
    /// корабль игрока (и при правиле «ракеты на полную дальность», байт 29) — `min(Р, max(D, R))`, прочие —
    /// `min(Р, D)`. Итог — не меньше 100.
    pub fn weapon_range(&self, s: &Ship, it: &GearItem) -> f64 {
        let extra = self.extra_module_bonus(it, "bonWRadius");
        let d = f64::from(it.range) + f64::from(self.ship_bonus(s, "bonWRadius") + extra);
        let d = if self.missile_gun(it) {
            let r = gun_param(self, it.kind, &it.name, "MissileRadius");
            if self.ai.bosses.contains(&s.id) || s.is_station() {
                d.max(r)
            } else if self.is_player_ship(s) || self.rule_on(29) {
                self.radar_reach(s).min(d.max(r))
            } else {
                self.radar_dist(s).min(d)
            }
        } else {
            d
        };
        d.max(self.rules.balance.hits.min_range)
    }

    /// Дальность радара для дальности орудия: годный радар — `max(0, дальность + бонус 4
    /// корабля)` (в бонусе — магнит); радара нет, сломан или недопустим по технике — 0; у игрока со стимулятором 21 —
    /// `× 2`. Артефакты радара: каждый действующий (надет, не сломан) — `+ kArtefactRadar` (600);
    /// При усилении добавляется `kArtefactRadarEx`. У игрока со сверхсканером дальность
    /// годного радара не меньше 25 000.
    pub fn radar_dist(&self, s: &Ship) -> f64 {
        const ART_RADAR: u8 = 14;
        let bonus = self.artifact_bonus(
            s,
            ART_RADAR,
            ("kArtefactRadar", 600.0),
            ("kArtefactRadarEx", 600.0),
        );
        let Some(radar) = s
            .gear
            .equipment
            .iter()
            .find(|i| i.kind == crate::ai::view::RADAR && i.installed && !i.broken)
            .filter(|i| self.usable_by_tech(s, i))
        else {
            return 0.0;
        };
        let mut d =
            (f64::from(radar.radar) + f64::from(self.ship_bonus(s, "bonRadar")) + bonus).max(0.0);
        if self.is_player_ship(s) {
            if crate::health::full(s, 21) {
                d *= self.rules.balance.hits.radar;
            }
            if self.ai.cheat_modes[4] == 1 {
                d = d.max(self.rules.balance.hits.radar_floor);
            }
        }
        d
    }

    /// Дальность радара там, где её берут режим приказов, сканер, карта галактики и ракетные орудия:
    /// у игрока при режиме «сверхсканер» — не меньше 25 000 и без годного радара.
    pub fn radar_reach(&self, s: &Ship) -> f64 {
        let d = self.radar_dist(s);
        if self.super_scan(s) {
            d.max(self.rules.balance.hits.radar_floor)
        } else {
            d
        }
    }

    /// Режим «сверхсканер» действует на корабль `s`.
    pub(crate) fn super_scan(&self, s: &Ship) -> bool {
        self.ai.cheat_modes[4] == 1 && self.is_player_ship(s)
    }

    /// Бой звезды за сутки: корабли `ids` в порядке списка звезды, планы дня, число
    /// шагов. На шаге `k`: удары астероидов (`k mod 4 = 0`), выстрелы шага, сдвиг астероидов, жар звезды.
    pub fn simulate_combat(
        &mut self,
        star: StarId,
        ids: &[ShipId],
        plans: &BTreeMap<ShipId, Plan>,
        steps: usize,
    ) -> CombatDay {
        self.combat_and_hooks(star, ids, plans, steps, Default::default())
            .0
    }

    pub(crate) fn combat_and_hooks(
        &mut self,
        star: StarId,
        ids: &[ShipId],
        plans: &BTreeMap<ShipId, Plan>,
        steps: usize,
        hooks: crate::hook::HookRun,
    ) -> (CombatDay, crate::hook::HookDay) {
        self.combat_with_orbits(star, ids, plans, steps, hooks, Vec::new())
    }

    pub(crate) fn combat_with_orbits(
        &mut self,
        star: StarId,
        ids: &[ShipId],
        plans: &BTreeMap<ShipId, Plan>,
        steps: usize,
        hooks: crate::hook::HookRun,
        orbits: Vec<crate::asteroid::Orbit>,
    ) -> (CombatDay, crate::hook::HookDay) {
        let mut f = Fight::new(self, star, ids, plans, steps);
        f.hooks = hooks;
        f.start_waiting();
        f.rocks.accept(orbits);
        let events = f.plan();
        f.take_off();
        f.burn_items();
        // Вылет за диаметр проверен в начале суток звезды, до решений.
        f.rocks.begin_star(true);
        let mut next = 0;
        // Один буфер на бой. Сами позиции заполняем заново в каждой
        // фазе шага и после удара: обработчик мог изменить корабли.
        let mut positions = Vec::with_capacity(f.order.len());
        // Таран «Клига» — на каждом шаге, только у идущих за кораблём.
        let kligs: Vec<ShipId> = f
            .order
            .iter()
            .copied()
            .filter(|id| {
                f.work.get(id).is_some_and(|s| {
                    s.look.dominator.is_some_and(|d| d.0 == KLIG)
                        && s.order.kind == OrderKind::Follow
                })
            })
            .collect();
        // Стазис: ракеты и астероиды стоят, ауры доминаторов не действуют.
        let still = f.w.cheat_stasis();
        for k in 0..steps {
            f.step.set(k);
            if !f.flights.is_empty() && !still {
                f.missiles_step_with(k, &mut positions);
            }
            // В стазисе удары астероидов не проверяются.
            if !still {
                f.rock_impacts(k, &mut positions);
            }
            while next < events.len() && events[next].step == k {
                let e = &events[next];
                if let Some(s) = f.work.get(&e.ship)
                    && let Some(slot) = gear_slot(s, e.slot, e.weapon)
                {
                    f.fire(&Ev { slot, ..*e }, k);
                }
                next += 1;
            }
            f.script_items_step(k);
            f.passes.set(k + 1);
            if !still {
                f.rocks.advance(k);
            }
            // `OnStep` 1…10 — в п. 4 шага.
            // Эти дела шага идут не по `k`, а по счётчику шагов `С = k + 1`.
            let c = k + 1;
            let part = steps / 11;
            if part > 0 && c % part == 0 && (1..=10).contains(&(c / part)) {
                f.on_step((c / part) as i32);
            }
            f.clear_marked_items(k);
            let eighth = steps / 8;
            if eighth > 0 && (k + 1) % eighth == 0 {
                f.mark_cargo_deaths(ids);
            }
            // Гибель в очереди — первой в проходе по кораблям.
            if k == steps / 4 {
                f.queued_deaths(ids, k);
            }
            if (c * 5) % steps == 0 && c * 5 <= steps * 3 {
                f.heat(k);
            }
            // Перехватчики флагманов: удары на `S div 5`, `2 · (S div 5)`, `3 · (S div 5)`,
            // расход энергии на `4 · (S div 5)` — перед уроном шока.
            let fifth = steps / 5;
            if fifth > 0 && c % fifth == 0 && c / fifth <= 3 {
                f.swarm_strikes(k);
            }
            // Урон шока — на шаге `4 · ⌊шагов / 5⌋`.
            if c == 4 * (steps / 5) {
                f.swarm_energy(k);
                f.shock_step(k);
            }
            if !still {
                f.rams(&kligs, k);
            }
            // Ауры «Бертора»: ремонт Террона и износ чужих доминаторских предметов на шаге `3 · ⌊шагов / 9⌋`.
            let ninth = if still { 0 } else { steps / 9 };
            if ninth > 0 && (c == ninth || c == 3 * ninth) {
                f.radial_step(k);
            }
            if ninth > 0 && c == 3 * ninth {
                f.aura_step(k);
            }
            f.turret_step(c, k);
            f.hook_step(k);
            f.berth_engines(k);
            f.mark_items();
        }
        // `OnStep` 11 — после всех шагов, до конца суток звезды.
        f.step.set(steps);
        f.on_step(11);
        f.queued_deaths(ids, steps);
        f.broken_deaths(ids, steps);
        f.mark_items();
        let Fight {
            plans: current,
            w,
            work,
            mut out,
            rocks,
            flights,
            next_missile,
            hooks,
            ..
        } = f;
        let dead: Vec<ShipId> = out.dead.iter().map(|d| d.0).collect();
        (out.missiles, out.missile_tracks) =
            crate::missiles::finish(flights, &dead, |m| w.missile_track(m));
        out.next_missile = next_missile;
        let had = !rocks.list.is_empty();
        let (_, list, tracks, rng) = rocks.finish_star(false);
        if had {
            out.rocks = Some((list, rng.0));
        }
        out.rock_tracks = tracks;
        out.ships = work;
        (out, hooks.finish(&current, steps))
    }

    /// Условия дня астероидов звезды: планеты по списку с радиусом графики, диаметр системы, радиус
    /// звезды.
    fn rock_env(&self, star: &Star, steps: usize) -> DayEnv {
        DayEnv {
            steps,
            diameter: self.kept_diameter(star),
            sys_radius: star.sys_radius,
            planets: star
                .planets
                .iter()
                .filter_map(|p| self.planets.get(p))
                .map(|p| PlanetCircle {
                    id: p.id,
                    orbit_r: p.orbit_r,
                    angle0: p.orbit_angle,
                    speed: p.orbit_speed,
                    radius: self.graph_radius(p),
                })
                .collect(),
        }
    }

    /// Отдельное попадание из скрипта, без суточного шага.
    pub(crate) fn script_damage(
        &mut self,
        t: ShipId,
        source: (Option<u32>, Option<u32>, Option<u32>),
        raw: i32,
        bits: u32,
        direct: bool,
    ) -> i32 {
        let Some(b) = self.ships.get(&t) else {
            return 0;
        };
        let star = b.star;
        let Some(st) = self.stars.get(&star) else {
            return 0;
        };
        let (ship, mid, iid) = source;
        let shooter = ship
            .or_else(|| {
                st.missiles
                    .iter()
                    .find(|x| Some(x.id) == mid)
                    .map(|x| x.owner)
            })
            .unwrap_or(0);
        // Как у `FireWeapon` и `WeaponHit`: посреди суток звезды — в идущем бою, его итог применит их конец; убитый остаётся
        // в звезде до конца её суток.
        self.script_fight(
            star,
            [Some(t), (shooter != 0).then_some(shooter)],
            |f, k| {
                let Some(id) = iid else {
                    let was = f.dead.contains_key(&t);
                    let d = f.scripted_hit(t, shooter, mid.unwrap_or(0), raw, bits, direct, k);
                    // Погибшему раньше от выстрела взрыв остаётся.
                    if d > 0 && !was && f.dead.contains_key(&t) {
                        f.out.quiet.insert(t);
                    }
                    return d;
                };
                let Some(it) = f.space.iter().find(|x| x.id == id).cloned() else {
                    return 0;
                };
                let blow = crate::rocks::Blow {
                    d: raw,
                    ..Default::default()
                };
                f.blast_ships(&it, 0, k, blow, Some(t))
            },
        )
    }

    /// Применить итог боя: снаряжение, генераторы, «враги», отношения, счётчики галактики, выпавшие предметы; дорожки
    /// погибших кончаются на кадре гибели, в плёнку идут попадания, гибели и выпадения. Погибшие остаются в мире с
    /// корпусом 0 — их убирает конец суток звезды.
    pub(crate) fn apply_combat(
        &mut self,
        star: StarId,
        day: &CombatDay,
        frame_of: impl Fn(usize) -> u16,
        events: &mut Vec<mv_film::Event>,
        tracks: &mut [mv_film::ShipTrack],
    ) {
        // Правки кодов действий посреди боя — первыми, поля боя затем из копий (`combat_events.rs`).
        crate::combat_events::apply_patches(self, &day.patches);
        // Переносятся только поля, которые меняет бой: план дня мог изменить прочее снаряжение (топливо прыжка). Очки
        // звания дошли до порога этим боем — «пора на военную базу».
        let mut ready = Vec::new();
        for (id, c) in &day.ships {
            let Some(s) = self.ships.get_mut(id) else {
                continue;
            };
            if day.fell.contains(id) {
                // Причина нужна player_death уже после переноса результатов боя.
                s.ai.death_cause = c.ai.death_cause;
                s.gear.equipment.retain(|i| {
                    c.gear
                        .equipment
                        .iter()
                        .any(|x| x.id == i.id && x.kind == i.kind)
                });
                s.gear.artifacts.retain(|i| {
                    c.gear
                        .artifacts
                        .iter()
                        .any(|x| x.id == i.id && x.kind == i.kind)
                });
                s.ai.sure_drop.clone_from(&c.ai.sure_drop);
            }
            let need = self.rules.balance.rank.need_points(s);
            copy_fight(s, c);
            for (_, it) in day.kept_nodes.iter().filter(|(k, _)| k == id) {
                let holds = |x: &Ship| x.gear.equipment.iter().any(|i| i.id == it.id);
                if holds(c) && !holds(s) {
                    s.gear.equipment.push(it.clone());
                }
            }
            if need > 0 && self.rules.balance.rank.can_promote(s) {
                ready.push(*id);
            }
        }
        self.refresh_combat_measures(day);
        for id in ready {
            self.rank_ready_message(id);
        }
        for &(id, n) in &day.bertor {
            self.ach_max(id, "BERTORSLAYER", n);
        }
        for &(a, kind, size) in &day.dom_kills {
            self.dom_kill_programs(a, kind, size);
        }
        // Достижения боя: ключи, поля статистики, `BOMBER` — не меньше 5 убитых бомбой игрока
        // за сутки в его звезде.
        for &(sid, key, n) in &day.ach {
            if n == 0 {
                self.ach_once(sid, key);
            } else {
                self.ach_add(sid, key, n);
            }
        }
        for &(sid, f, n) in &day.ach_stats {
            self.ach_stat(sid, f, n);
        }
        for (&sid, &n) in &day.bomb_kills {
            if n >= self.rules.balance.hits.bomber
                && self.ships.get(&sid).is_some_and(|s| s.star == star)
            {
                self.ach_once(sid, "BOMBER");
            }
        }
        for &(p, c) in &day.reveals {
            self.reveal_series(p, c);
        }
        // «Игрок сбил астероид»: пузырь вида 0 `AsteroidKill`, новый заменяет прежний; `<Money>` и `<Planet>`
        // жёлтым.
        for (sid, key, planet, money) in &day.rock_news {
            let Some(t) = self.lines_opt(key) else {
                continue;
            };
            let me = self
                .ships
                .get(sid)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            let y = |v: &str| format!("<color=255,240,100>{v}</color>");
            let t = t
                .replace("<Player>", &me)
                .replace("<Money>", &y(&money.unwrap_or(0).to_string()))
                .replace("<Planet>", &y(planet));
            self.upsert_message(*sid, "AsteroidKill", 0, self.day as i32, t);
            // Деньги за астероид — `Sound.Sell` прямо из расчёта суток.
            if money.is_some() {
                self.day_sounds.push((*sid, "Sound.Sell"));
            }
        }
        for (sid, key, n) in &day.bad_rewards {
            self.bad_reward_news(*sid, key, *n);
        }
        for &(sid, dead, key) in &day.lost_companions {
            self.companion_lost_message(sid, dead, key);
        }
        // Поломка в бою: пузырь вида 8 без ключа, такой же текст в очереди — не добавляется.
        for (sid, text) in &day.broken {
            self.trouble_message(*sid, text.clone());
        }
        for &(pid, i, delta) in &day.planet_rel {
            if let Some(r) = self
                .planets
                .get_mut(&pid)
                .and_then(|p| p.ai.relations.get_mut(i))
            {
                *r = (i32::from(*r) + delta).clamp(0, 100) as u8;
            }
        }
        self.ai.next_item_id = day.next_item;
        self.ai.rng = day.galaxy_rng;
        self.ai.next_missile = day.next_missile;
        if let Some(st) = self.stars.get_mut(&star) {
            st.missiles = day.missiles.clone();
        }
        for (n, id) in day.fell.iter().enumerate() {
            let before = &day.fell[..n];
            if day.hit_dead.contains(id) {
                self.death_recount_after(star, before, *id);
            }
            for kill in day.kills.iter().filter(|k| k.victim == *id) {
                self.kill_relations(kill, before);
            }
        }
        self.ai.events.extend(day.galaxy_events.iter().cloned());
        for (n, h) in day.shots.iter().enumerate() {
            events.push(mv_film::Event {
                frame: frame_of(h.step),
                kind: mv_film::EventKind::Shot {
                    from: h.from,
                    to: h.to,
                    to_kind: h.to_kind,
                    effect: h.effect,
                    palette: h.palette,
                    damage: h.damage,
                    killed: h.killed,
                    sound: h.sound,
                },
            });
            if let Some(&side) = day.tints.get(&n) {
                events.push(mv_film::Event {
                    frame: frame_of(h.step),
                    kind: mv_film::EventKind::ShotNumber { to: h.to, side },
                });
            }
        }
        events.extend(day.script_drops.iter().map(|&(k, kind)| mv_film::Event {
            frame: frame_of(k),
            kind,
        }));
        self.put_drops(star, &day.drops, &frame_of, events);
        self.apply_rocks(star, day, &frame_of, events);
        for &(id, k) in &day.dead {
            let frame = frame_of(k);
            // Стоящий на планете или в стыковке гибнет без взрыва — картинка просто убирается. Кто
            // эти сутки провёл в гипере, того на сцене и не было — дорожки нет.
            // Погиб раньше, чем дошёл до планеты или станции, — в космосе: посадки в плёнке нет, взрыв есть.
            let landings = events.len();
            events.retain(|e| {
                let berth = matches!(e.kind,
                    mv_film::EventKind::Land { ship, .. } | mv_film::EventKind::Dock { ship, .. } if ship == id);
                !(berth && e.frame > frame)
            });
            let in_flight = events.len() < landings;
            let grounded = !in_flight
                && self.ships.get(&id).is_some_and(|s| {
                    (s.planet.is_some() || s.docked.is_some()) && s.order.kind != OrderKind::TakeOff
                        || s.hyper && !tracks.iter().any(|t| t.id == id)
                });
            if !grounded && !day.quiet.contains(&id) {
                events.push(mv_film::Event {
                    frame,
                    kind: mv_film::EventKind::Destroyed { ship: id },
                });
            }
            for t in tracks.iter_mut().filter(|t| t.id == id) {
                t.to = t.to.min(frame);
                t.from = t.from.min(t.to);
            }
        }
        events.sort_by_key(|e| e.frame);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ready {
    No,
    Fixed(i32),
}

/// Расчёт боя одной звезды.
pub(crate) struct Fight<'a> {
    /// Мир — изменяемый: коды действий скриптов в бою исполняются по месту события, копии кораблей
    /// перед кодом переносятся в мир и после него берутся обратно ([`Fight::event`]).
    pub(crate) w: &'a mut World,
    pub(crate) plans: std::borrow::Cow<'a, BTreeMap<ShipId, Plan>>,
    pub(crate) steps: usize,
    /// Отдельный FireWeapon между сутками звезды игрока.
    pub(crate) between_player_days: bool,
    pub(crate) hooks: crate::hook::HookRun,
    /// Копии кораблей звезды в космосе.
    pub(crate) work: BTreeMap<ShipId, Ship>,
    /// Те же корабли в порядке списка звезды.
    pub(crate) order: Vec<ShipId>,
    /// Погибшие и шаг гибели.
    pub(crate) dead: BTreeMap<ShipId, usize>,
    pub(crate) out: CombatDay,
    /// Как рисовать следующее попадание.
    pub(crate) vis: Vis,
    /// Точки предметов звезды (в начале суток и выпавших) — для разлёта.
    pub(crate) items: Vec<(f64, f64)>,
    /// Для предела кусков выброшенное входит в список только в п. 4.
    /// Шаг первого прохода разлёта и первый шаг в жаре, если есть.
    pub(crate) node_flights: Vec<(usize, Option<usize>)>,
    pub(crate) raw: std::cell::Cell<i32>,
    /// Итог последнего расчёта урона со знаком: поглощённое импульсными щитами — отрицательное.
    pub(crate) signed: std::cell::Cell<i32>,
    /// Попадания идущего выстрела по порядку — цель и урон со знаком: для отражения.
    shot_hits: Vec<(ShipId, i32)>,
    /// Номер последнего попадания в плёнке боя ([`CombatDay::shots`]); `None` — попадания не было.
    last_shot: Option<usize>,
    /// Орудие из аргумента FireWeapon. Может лежать вне снаряжения корабля.
    pub(crate) script_gun: Option<GearItem>,
    /// Пути кораблей при выстреле или пуске из кода посреди шага: планов у вложенного расчёта нет.
    pub(crate) ways: BTreeMap<ShipId, Way>,
    /// Цели назначенных выстрелов по стрелку и орудию: поломка снимает цель орудия, но не события.
    planned: BTreeMap<(ShipId, u32), (u8, u32)>,
    /// Идущий шаг суток.
    pub(crate) step: std::cell::Cell<usize>,
    /// Сколько проходов разлёта за сутки уже сделано: выброшенное раньше прохода своего шага попадает в
    /// звезду на нём, позже — на следующем.
    pub(crate) passes: std::cell::Cell<usize>,
    /// Радиус урона звезды.
    pub(crate) radius: f64,
    /// Звезда и её зерно как `u32` — для разлёта минералов.
    pub(crate) star: StarId,
    pub(crate) seed: u32,
    /// Астероиды звезды по шагам.
    pub(crate) rocks: RockDay,
    /// Предметы звезды в начале суток и уничтоженные за сутки.
    pub(crate) space: Vec<SpaceItem>,
    pub(crate) gone: Vec<u32>,
    /// Предметы, отмеченные взрывами этого шага: признак — в конце шага, уход — на следующем.
    pub(crate) marked: Vec<u32>,
    /// Снаряды звезды по порядку списка и счётчик номеров снарядов.
    pub(crate) flights: Vec<crate::missiles::Flight>,
    pub(crate) next_missile: u32,
    /// Корабль, из которого сейчас вылетают предметы; 0 — нет.
    pub(crate) dropper: ShipId,
    /// Корабли, чья гибель сейчас исполняется: урон из кода выброса их не трогает — запись корабля вынута.
    pub(crate) falling: Vec<ShipId>,
    /// Разбитые записью `HullHP` в идущих сутках с плёнкой: ссылки на них снимаются, как только код кончился
    /// ([`World::forget_broken`]).
    pub(crate) forgotten: Vec<ShipId>,
    /// Кто к идущему шагу уже ушёл, сел, пришёл или долетел: поля движения, какими их видят коды ([`moved`]).
    pub(crate) moved: BTreeMap<ShipId, moved::Moved>,
}

impl<'a> Fight<'a> {
    /// Расчёт боя звезды на копиях кораблей в космосе (в порядке `ids`), её астероидов и предметов.
    pub(crate) fn new(
        w: &'a mut World,
        star: StarId,
        ids: &[ShipId],
        plans: &'a BTreeMap<ShipId, Plan>,
        steps: usize,
    ) -> Fight<'a> {
        let st = w.stars.get(&star);
        let mut rocks = match st {
            Some(st) => RockDay::new(st.asteroids.clone(), ShipRng(st.rng), w.rock_env(st, steps)),
            None => RockDay::new(Vec::new(), ShipRng(0), w.rock_env(&empty_star(), steps)),
        };
        rocks.params = w.rules.balance.debris.clone();
        rocks.star_core = w.rules.balance.projectiles.core;
        let items = st.map_or_else(Vec::new, |s| s.items.iter().map(|i| (i.x, i.y)).collect());
        let radius = st.map_or(0.0, |s| s.damage_radius);
        let seed = st.map_or(0, |s| s.seed as u32);
        // Спасательной капсулы для боя нет: ни выстрел, ни ракета, ни взрыв, ни жар её не берут.
        let space = st.map_or_else(Vec::new, |s| {
            let seen = s.items.iter().filter(|i| !w.is_capsule(i.id));
            seen.cloned().collect()
        });
        let flights = st.map_or_else(Vec::new, |s| {
            s.missiles
                .iter()
                .map(|m| crate::missiles::Flight::new(m.clone(), 0))
                .collect()
        });
        // В бою — корабли в космосе и взлетающие за сутки ([`Self::take_off`]).
        let takes_off = |s: &Ship| {
            !s.hyper
                && plans
                    .get(&s.id)
                    .is_some_and(|p| matches!(p.end, End::TakeOff))
        };
        let mut work = BTreeMap::new();
        let mut order = Vec::new();
        for id in ids {
            if let Some(s) = w
                .ships
                .get(id)
                .filter(|s| s.star == star && (in_space(s) || takes_off(s)))
            {
                work.insert(*id, s.clone());
                order.push(*id);
            }
        }
        let out = CombatDay {
            next_item: w.ai.next_item_id,
            galaxy_rng: w.ai.rng,
            ..CombatDay::default()
        };
        let next_missile = w.ai.next_missile;
        Fight {
            w,
            plans: std::borrow::Cow::Borrowed(plans),
            steps,
            between_player_days: false,
            work,
            order,
            dead: BTreeMap::new(),
            out,
            vis: Vis {
                from: 0,
                effect: ShotEffect::NoGraph,
                palette: 0,
                sound: false,
            },
            items,
            node_flights: Vec::new(),
            raw: std::cell::Cell::new(0),
            signed: std::cell::Cell::new(0),
            shot_hits: Vec::new(),
            last_shot: None,
            script_gun: None,
            ways: BTreeMap::new(),
            planned: BTreeMap::new(),
            step: std::cell::Cell::new(0),
            passes: std::cell::Cell::new(0),
            radius,
            star,
            seed,
            rocks,
            space,
            hooks: Default::default(),
            gone: Vec::new(),
            marked: Vec::new(),
            flights,
            next_missile,
            dropper: 0,
            falling: Vec::new(),
            forgotten: Vec::new(),
            moved: BTreeMap::new(),
        }
    }

    pub(crate) fn take_off(&mut self) {
        for s in self.work.values_mut() {
            (s.planet, s.docked) = (None, None);
        }
    }

    /// Есть ли в звезде игрок в обычном космосе на этом шаге: взлетающий — уже да.
    pub(crate) fn player_out(&self) -> bool {
        self.w.player_in_open_space(self.star)
            || self
                .work
                .values()
                .any(|s| in_space(s) && self.w.is_player_ship(s))
    }

    /// Вид мира для отношений и дальности радара (лёгкий: без списков звёзд); корабли — какими стали к этому шагу боя.
    pub(crate) fn view(&self) -> View<'_> {
        View::in_fight(self.w, &self.work)
    }
}

/// Корпус есть, и он разбит: прочность ≤ 0.
pub(crate) fn broken(s: &Ship) -> bool {
    crate::targets::hull_hp(s).is_some_and(|h| h <= 0)
}

/// Пустая звезда — на случай боя в звезде, которой нет в мире.
fn empty_star() -> Star {
    Star {
        id: 0,
        name: String::new(),
        x: 0.0,
        y: 0.0,
        graph: String::new(),
        bg: 0,
        seed: 0,
        rng: 0,
        safe_radius: 0.0,
        sys_radius: 0.0,
        damage_radius: 0.0,
        planets: Vec::new(),
        asteroids: Vec::new(),
        items: Vec::new(),
        ai: Default::default(),
        days_without_player: 0,
        days_without_birth: 0,
        presence: 0,
        map_kept: None,
        missiles: Vec::new(),
    }
}

/// Раскладка плёнки: выстрелы, связанные общим объектом — стрелком или целью любого вида (корабль, астероид,
/// предмет, снаряд; хозяина снаряда цель-снаряд не связывает), — распределяются по шагам от 5 до 175. Прежний шаг
/// определяет порядок внутри группы.
fn space_film_events(events: &mut [Ev], targets: &BTreeMap<(ShipId, usize), (u8, u32)>) {
    let mut links: BTreeMap<(u8, u32), Vec<(u8, u32)>> = BTreeMap::new();
    for event in events.iter() {
        let from = (TARGET_SHIP, event.ship);
        let to = targets[&(event.ship, event.slot)];
        links.entry(from).or_default().push(to);
        links.entry(to).or_default().push(from);
    }

    let mut groups = BTreeMap::new();
    for &id in links.keys() {
        if groups.contains_key(&id) {
            continue;
        }
        let mut stack = vec![id];
        while let Some(object) = stack.pop() {
            if let std::collections::btree_map::Entry::Vacant(e) = groups.entry(object) {
                e.insert(id);
                stack.extend(&links[&object]);
            }
        }
    }

    let group = |ship: ShipId| groups[&(TARGET_SHIP, ship)];
    let mut sizes = BTreeMap::<(u8, u32), usize>::new();
    for event in events.iter() {
        *sizes.entry(group(event.ship)).or_default() += 1;
    }
    // Шаг копится в 24 битах: `w := 5`, после каждого события `w := w + 170 / n`.
    use crate::path::r24;
    let mut at = BTreeMap::<(u8, u32), f64>::new();
    for event in events.iter_mut() {
        let g = group(event.ship);
        let w = at.entry(g).or_insert(5.0);
        event.step = w.round_ties_even() as usize;
        *w = r24(*w + r24(170.0 / sizes[&g] as f64));
    }
    events.sort_by_key(|e| e.step);
}

impl Fight<'_> {
    /// Подбор в конце шага, после выстрелов и аур.
    pub(crate) fn hook_step(&mut self, step: usize) {
        let start = self.hooks.out.picked.len();
        self.hooks
            .step(&self.work, &self.plans, step, &self.dead, &self.gone);
        // Крюк работает после выстрелов шага. Со следующего шага выстрелы,
        // ракеты и код предметов должны видеть ту же точку, что и плёнка.
        for (&id, path) in &self.hooks.out.pulls {
            let Some(&(_, at)) = path.last().filter(|(k, _)| *k == step) else {
                continue;
            };
            if let Some(it) = self.space.iter_mut().find(|it| it.id == id) {
                (it.x, it.y) = at;
            }
            if let Some(st) = self.w.stars.get_mut(&self.star) {
                if let Some(it) = st.items.iter_mut().find(|it| it.id == id) {
                    (it.x, it.y) = at;
                }
                if let Some(it) = st.ai.items.iter_mut().find(|it| it.id == id) {
                    (it.x, it.y) = at;
                }
            }
        }
        for n in start..self.hooks.out.picked.len() {
            let (ship, item) = self.hooks.out.picked[n];
            let star = self.star;
            let stuck = self.with_world_updates(Some(ship), |w| {
                let pickup = crate::hook::HookDay {
                    picked: vec![(ship, item)],
                    ..Default::default()
                };
                w.apply_hooks(star, &pickup);
                // Подобранный товар стал количеством в трюме. Его отдельная запись в космосе больше не нужна.
                if w.ai.space_gear.get(&item).is_some_and(|g| g.kind <= 7) {
                    w.ai.space_gear.remove(&item);
                }
                w.ships
                    .get(&ship)
                    .is_some_and(|s| !s.is_station() && w.formula_speed(s) <= 0.0)
            });
            if stuck {
                self.halt(ship);
            }
            self.gone.push(item);
            for s in self.work.values_mut() {
                for weapon in &mut s.gear.equipment {
                    if weapon.target == (TARGET_ITEM, item) {
                        weapon.target = (0, 0);
                    }
                }
            }
            self.unplan((TARGET_ITEM, item));
        }
    }

    /// Узлов пути, пройденных кораблём `id` к началу шага `k`: простои на втягивании шагов не дают.
    fn walked(&self, id: ShipId, k: usize) -> usize {
        let idle = (self.hooks.out.idle_at.get(&id))
            .map_or(0, |steps| steps.partition_point(|&step| step < k));
        k.saturating_sub(idle)
    }

    /// Посадка и стыковка возвращают выход всех двигателей к 100 — на
    /// шаге, которым корабль сел: попадания по севшему снижают его снова. Втягивание и подбор посадку отменяют.
    fn berth_engines(&mut self, k: usize) {
        for (&id, p) in self.plans.iter() {
            if !matches!(p.end, End::Land(_) | End::Dock(_)) || self.dead.contains_key(&id) {
                continue;
            }
            let at = p.stop.min(p.nodes.len()).max(1);
            let (was, now) = (self.walked(id, k), self.walked(id, k + 1));
            let held = now <= k || self.hooks.out.picked.iter().any(|(ship, _)| *ship == id);
            if was >= at || now < at || held {
                continue;
            }
            if let Some(s) = self.work.get_mut(&id) {
                for e in (s.gear.equipment.iter_mut()).filter(|i| i.kind == ENGINE) {
                    e.out = 100;
                }
            }
        }
    }

    /// Цель стыковки `t` погибла посреди суток: у летящих к ней приказ и путь снимаются,
    /// до конца суток они стоят на месте. Долетавший в эти сутки остаётся в плёнке с последней прозрачностью. Уже
    /// пристыкованный гибнет вместе с ней в конце суток.
    pub(crate) fn docking_lost(&mut self, t: ShipId) {
        let k = self.step.get();
        let at = t | OBJ_SHIP_BIT;
        let ids: Vec<ShipId> = (self.plans.iter())
            .filter(|(id, p)| {
                **id != t
                    && !self.dead.contains_key(id)
                    && match p.end {
                        End::Dock(d) => {
                            d == t && self.walked(**id, k) < p.stop.min(p.nodes.len()).max(1)
                        }
                        _ => p.order.kind == OrderKind::Land && p.order.obj == at,
                    }
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            let walked = self.walked(id, k);
            let Some(p) = self.plans.to_mut().get_mut(&id) else {
                continue;
            };
            let path = p.stop.min(p.nodes.len());
            let done = walked.min(path);
            // Первую половину пути корабль непрозрачен: событие — только у начавшего таять.
            let fades = matches!(p.end, End::Dock(_)) && done * 2 > path;
            p.nodes.truncate(done);
            p.stop = done;
            p.end = End::Move;
            p.order.clear();
            p.absolute = Some(false);
            let p = p.clone();
            if let Some(s) = self.work.get_mut(&id) {
                s.order.clear();
            }
            if let Some(way) = self.w.ai.script_paths.get_mut(&id) {
                way.truncate(done);
            }
            if let Some(x) = self.out.reconnected.get_mut(&id) {
                *x = p.clone();
            }
            self.out.halted.insert(id, p);
            if fades {
                let path = u16::try_from(path).unwrap_or(u16::MAX);
                self.out
                    .events
                    .push((done, EventKind::DockLost { ship: id, path }));
            }
        }
    }

    fn halt(&mut self, id: ShipId) {
        self.halt_at(id, self.hooks.walked(id));
    }

    /// Остаток пути с шага `k` стирается: разбитый по пути не идёт.
    pub(crate) fn halt_from(&mut self, id: ShipId, k: usize) {
        let idle = (self.hooks.out.idle_at.get(&id))
            .map_or(0, |steps| steps.partition_point(|&step| step < k));
        let nodes = self.plans.get(&id).map_or(0, |p| p.nodes.len());
        self.halt_at(id, k.saturating_sub(idle).min(nodes));
    }

    /// Путь кончается после `done` узлов.
    fn halt_at(&mut self, id: ShipId, done: usize) {
        let Some(s) = self.work.get(&id) else {
            return;
        };
        let order = s.order;
        let drop = order.kind == OrderKind::Fly && s.ai.script_absolute == 0;
        if !self.plans.contains_key(&id) {
            return;
        }
        let Some(p) = self.plans.to_mut().get_mut(&id) else {
            return;
        };
        let leaves = matches!(p.end, End::HoleEnter { .. } | End::Depart { .. });
        if leaves && done >= p.nodes.len() {
            // Путь пройден — корабль уже в дыре или в гипере.
            return;
        }
        p.nodes.truncate(done);
        if let Some(left) = &mut p.before_left {
            *left = (done, order);
            p.stop = p.stop.min(done);
        } else {
            p.stop = done.min(p.nodes.len());
            // Крюк тянет и дальше: после следующего подбора уход так же начат.
            p.burn_off |= matches!(p.end, End::Depart { .. });
            p.end = End::Move;
            p.order = order;
            if p.burn_off {
                (p.order.x, p.order.y) = (0.0, 0.0);
            }
            p.absolute = None;
        }
        if drop {
            p.order.kind = OrderKind::None;
            p.absolute = Some(false);
        }
        let p = p.clone();
        if let Some(path) = self.w.ai.script_paths.get_mut(&id) {
            path.truncate(done);
        }
        if let Some(x) = self.out.reconnected.get_mut(&id) {
            *x = p.clone();
        }
        self.out.halted.insert(id, p);
        if !leaves {
            return;
        }
        for (&f, p) in self.plans.to_mut().iter_mut() {
            if let Some((stop, order)) = p.before_left
                && order.obj == id
            {
                (p.stop, p.order, p.end) = (stop, order, End::Move);
                // Доминатору вместо следования был выдан прыжок «абсолютно» — и он отменяется.
                p.absolute = None;
                p.before_left = None;
                self.out.halted.insert(f, p.clone());
            }
        }
    }

    /// План выстрелов с износом орудий стрелков (раздел 6).
    pub(crate) fn plan(&mut self) -> Vec<Ev> {
        let mut events = Vec::new();
        let mut targets = BTreeMap::new();
        // Раскладка — только в сутки с записью плёнки: на стоянке и в гипере шагов тоже 200, но выстрел идёт на
        // своём шаге из скорости.
        let film = self.steps == 200 && self.w.star_films(self.star);
        for id in self.order.clone() {
            // Взлетающий в момент плана ещё не в космосе.
            let Some(s) = self.work.get(&id).filter(|s| in_space(s)) else {
                continue;
            };
            // Программы «W-Кодер» и «системное отключение» — орудия не стреляют; в стазисе — никто,
            // кроме игроков.
            if matches!(crate::dom_program::program_on(s), Some(7 | 11)) || self.stands_still(id) {
                continue;
            }
            let bonus = s
                .gear
                .bonuses
                .iter()
                .find(|&&(kind, _)| kind == 39)
                .map_or(0, |&(_, value)| value.min(SHIP_ATTACKS_MAX));
            let passes = bonus.saturating_add(1);
            for _ in 0..passes {
                let Some(s) = self.work.get(&id) else {
                    break;
                };
                let slots: Vec<_> = s
                    .gear
                    .equipment
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| {
                        (WEAPON_FIRST..=WEAPON_LAST).contains(&it.kind) && it.installed
                    })
                    .filter(|(_, it)| self.target_here(it.target))
                    .filter(|(_, it)| it.target != (TARGET_SHIP, id))
                    .map(|(i, it)| {
                        let base = gun_param(self.w, it.kind, &it.name, "Speed");
                        (
                            i,
                            it.id,
                            base + f64::from(self.w.item_bonus(it, "bonShotSpeed")),
                            it.target,
                        )
                    })
                    .collect();
                for (slot, weapon, speed, target) in slots {
                    let Some(s) = self.work.get(&id) else { break };
                    let Some(current) = gear_slot(s, slot, weapon) else {
                        continue;
                    };
                    if film {
                        targets.insert((id, slot), target);
                    }
                    self.planned.insert((id, weapon), target);
                    // Лишние атаки: всего событий столько, сколько атак, лишние — на тот же шаг перед
                    // основным; у торпед и ракет событие одно; износ — только за основное.
                    let extra = s
                        .gear
                        .equipment
                        .get(current)
                        .filter(|it| !self.w.missile_gun(it))
                        .map_or(0, |it| weapon_attacks(self.w, it) - 1);
                    for _ in 0..=extra {
                        events.push(Ev {
                            step: shot_step(speed, self.steps),
                            ship: id,
                            slot,
                            weapon,
                        });
                    }
                    self.wear(id, current, passes);
                }
            }
        }
        events.sort_by_key(|e| e.step);
        if film {
            space_film_events(&mut events, &targets);
        }
        events
    }

    /// Стазис: корабль — не игрока: не стреляет и не получает периодического урона.
    pub(crate) fn stands_still(&self, id: ShipId) -> bool {
        self.w.cheat_stasis() && !(self.w.ships.get(&id)).is_some_and(|s| self.w.is_player_ship(s))
    }

    /// Цель орудия есть в звезде в момент плана: корабль в космосе, астероид, предмет.
    fn target_here(&self, (kind, id): (u8, u32)) -> bool {
        match kind {
            TARGET_SHIP => self.work.get(&id).is_some_and(in_space),
            TARGET_ROCK => self.rocks.index(id).is_some(),
            TARGET_ITEM => self.space.iter().any(|i| i.id == id),
            TARGET_MISSILE => self.missile(id).is_some(),
            _ => false,
        }
    }

    /// Цель орудия в назначенном выстреле — из плана: у события она своя. Поломка, и новое
    /// назначение целей посреди суток её не меняют, снимает её только гибель
    /// или пропажа самой цели.
    pub(crate) fn gun_target(&self, ship: ShipId, it: &GearItem) -> (u8, u32) {
        let planned = self.planned.get(&(ship, it.id)).copied();
        planned.unwrap_or(it.target)
    }

    /// Убранная из звезды цель исчезает и у снарядов сразу, до следующего наведения.
    pub(crate) fn unplan(&mut self, target: (u8, u32)) {
        for flight in &mut self.flights {
            let m = &mut flight.m;
            for t in [&mut m.target, &mut m.prev_target] {
                if *t == target {
                    *t = (0, 0);
                }
            }
        }
        for t in self.planned.values_mut().filter(|t| **t == target) {
            *t = (0, 0);
        }
    }

    /// Износ орудия стрелка за событие (раздел 6): `U · 2` генератора стрелка, на число заходов корабля `passes`, если их
    /// больше одного, — и дальше общее правило износа «использование»: у игрока — сложность, болезнь и стимулятор. У доминатора износа и тяги нет.
    fn wear(&mut self, id: ShipId, slot: usize, passes: i32) {
        let w = &*self.w;
        let Some(s) = self.work.get_mut(&id) else {
            return;
        };
        // По виду корабля: у доминаторов модов с другим владельцем (клисаны ShuKlissan) износа и тяги тоже нет.
        if dominator(s) {
            return;
        }
        let mut rng = ShipRng(s.ai.rng);
        let u = rng.unit();
        s.ai.rng = rng.0;
        let Some(it) = s.gear.equipment.get(slot) else {
            return;
        };
        let item = it.id;
        const ILL_WEAR3: usize = 10;
        let ill = if (s.human || s.player.is_some()) && s.gear.full_effect(ILL_WEAR3) {
            w.rules.balance.attrition.day
        } else {
            1.0
        };
        let x = u * w.rules.balance.combat.weapon_wear * ill / f64::from(passes.max(1));
        self.wear_item(id, false, slot, x, crate::scripts::events::ON_REDUCE_EQ_USE);
        self.break_message(id, item, "BrokenInUse");
    }

    /// Для уже назначенного выстрела посадка, уход в гипер и вход в дыру ссылку не снимают: севший и ушедший — в
    /// последнем узле своего пути. Выстрел скрипта (`FireWeapon`) не смотрит и этого: разбитый, стоящий на планете, у
    /// станции или в гипере стреляет и получает прямое попадание там, где записан.
    pub(crate) fn firing_position(&self, id: ShipId, k: usize) -> Option<(f64, f64)> {
        if self.script_gun.is_some() {
            return self.work.contains_key(&id).then(|| self.last_pos(id, k));
        }
        self.position_at(id, k, true)
    }

    /// Положение корабля на шаге `k` (после `k` шагов пути) и есть ли он в космосе.
    pub(crate) fn at(&self, id: ShipId, k: usize) -> Option<(f64, f64)> {
        self.position_at(id, k, false)
    }

    fn position_at(&self, id: ShipId, k: usize, shot: bool) -> Option<(f64, f64)> {
        // Разбитый скриптом до конца суток звезды ни целью, ни стрелком не бывает, как и погибший.
        if self.dead.contains_key(&id) || self.work.get(&id).is_some_and(broken) {
            return None;
        }
        self.place(id, k, shot)
    }

    /// Место корабля на шаге `k`, даже разбитого: `DealDamageToShip` прочность цели не проверяет. `shot` — посадка ссылку не снимает ([`Self::firing_position`]).
    pub(crate) fn place(&self, id: ShipId, k: usize, shot: bool) -> Option<(f64, f64)> {
        let s = self.work.get(&id)?;
        // Не в космосе — взлетающий в момент плана, до [`Self::take_off`], и бой из скрипта, где его нет.
        if k == 0 && !in_space(s) {
            return None;
        }
        let Some(p) = self.plans.get(&id) else {
            return Some((s.x, s.y));
        };
        let k = self.walked(id, k);
        let stop = p.stop.min(p.nodes.len());
        let leaves = matches!(
            p.end,
            End::Land(_) | End::Dock(_) | End::Depart { .. } | End::HoleEnter { .. }
        );
        let leaves_at = if matches!(p.end, End::Land(_) | End::Dock(_)) {
            stop.max(1)
        } else {
            stop
        };
        if leaves && k >= leaves_at && !shot {
            return None;
        }
        Some(self.path_point(id, p, k.min(stop)))
    }

    fn path_point(&self, id: ShipId, p: &Plan, n: usize) -> (f64, f64) {
        if n == 0 {
            (p.start.x, p.start.y)
        } else {
            self.w
                .ai
                .script_paths
                .get(&id)
                .and_then(|path| path.get(n - 1))
                .unwrap_or(&p.nodes[n - 1])
                .pt()
        }
    }

    /// «Бой с игроком»: выстрел прямого орудия по кораблю, попадание снаряда в игрока,
    /// жар звезды, удар перехватчика. Отметка звезды — для скриптов, у каждого игрока своя — для его перелёта и плёнки.
    pub(crate) fn flag_fight(&mut self, a: ShipId, b: ShipId) {
        for id in [a, b] {
            if (self.work.get(&id)).is_some_and(|s| self.w.is_player_ship(s)) {
                self.w.script_film_flags.entry(self.star).or_default()[0] = true;
                self.w.fought.insert(id);
            }
        }
    }

    /// Событие относится только к камере участника, даже когда общую плёнку смотрят
    /// несколько игроков. Точки нужны до применения урона и гибели.
    pub(crate) fn camera_event(
        &mut self,
        k: usize,
        ship: ShipId,
        start: (f64, f64),
        end: (f64, f64),
    ) {
        if self
            .work
            .get(&ship)
            .is_some_and(|s| self.w.is_player_ship(s))
        {
            self.out.camera.push(mv_film::CameraEvent {
                ship,
                // На кадре 0 показано исходное положение. Шаги боя 0..steps
                // соответствуют шагам камеры 1…200.
                frame: crate::sim::frame_of(k + 1, self.steps),
                start: (start.0 as f32, start.1 as f32),
                end: (end.0 as f32, end.1 as f32),
            });
        }
    }

    /// Камера стрелка — у обычного выстрела и «взрыва при гибели».
    pub(crate) fn shot_camera(
        &mut self,
        k: usize,
        from: ShipId,
        shot: Option<Shot>,
        a: (f64, f64),
        b: (f64, f64),
    ) {
        if matches!(shot, Some(Shot::Normal | Shot::Exploder)) {
            self.camera_event(k, from, a, b);
        }
    }

    fn fire(&mut self, e: &Ev, k: usize) {
        let Some(s) = self.work.get(&e.ship) else {
            return;
        };
        // Стрелок с гибелью в очереди не стреляет.
        if crate::dom_program::doomed(s) {
            return;
        }
        let Some(it) = s.gear.equipment.get(e.slot).filter(|i| i.installed) else {
            return;
        };
        let target = self.gun_target(e.ship, it);
        let range = self.w.weapon_range(s, it);
        // Блок орудия: при силе > 0,01 — `U` стрелка; `U < сила` — выстрела нет; сила −1 в обоих
        // случаях.
        let block = f64::from(crate::effects::effect(s, crate::effects::BLOCK_WEAPON));
        if block > 0.01
            && let Some(s) = self.work.get_mut(&e.ship)
        {
            let mut g = ShipRng(s.ai.rng);
            let u = g.unit();
            s.ai.rng = g.0;
            crate::effects::reduce_effect(s, crate::effects::BLOCK_WEAPON, 1.0);
            if u < block {
                return;
            }
        }
        self.shoot(e, k, target, range);
    }

    fn fired_weapon(&self, e: &Ev) -> Option<&GearItem> {
        self.script_gun.as_ref().or_else(|| {
            let s = self.work.get(&e.ship)?;
            let slot = gear_slot(s, e.slot, e.weapon)?;
            s.gear.equipment.get(slot)
        })
    }

    /// Общая часть обычного и скриптового выстрела.
    fn shoot(&mut self, e: &Ev, k: usize, (to_kind, target): (u8, u32), range: f64) {
        let Some(it) = self.fired_weapon(e) else {
            return;
        };
        let gun = Gun::new(self.w, it, range);
        // Скрипт не запускает ракету: по кораблю такой выстрел пустой,
        // по предмету или астероиду попадает на месте.
        if self.script_gun.is_some() && gun.shot.missile() && to_kind == TARGET_SHIP {
            return;
        }
        // Пуск ракет и стрельба не по кораблям «бой с игроком» не ставят.
        if self.script_gun.is_none() && gun.shot.missile() {
            self.launch(e, k);
            return;
        }
        match to_kind {
            TARGET_SHIP => self.fire_ship(e, &gun, target, k),
            TARGET_ROCK => self.fire_rock(e.ship, &gun, target, k),
            TARGET_ITEM => self.fire_item(e.ship, &gun, target, k),
            TARGET_MISSILE => self.fire_missile(e.ship, &gun, target, k),
            _ => {}
        }
    }

    /// Выстрел по кораблю: при `расстояние² < 1,3 · дальность²` — по виду выстрела.
    fn fire_ship(&mut self, e: &Ev, gun: &Gun, target: ShipId, k: usize) {
        let range = gun.range;
        let (Some(a), Some(b)) = (
            self.firing_position(e.ship, k),
            self.firing_position(target, k),
        ) else {
            return;
        };
        let r2 = self.w.rules.balance.combat.range_squared * range * range;
        if self.script_gun.is_none() && (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2) >= r2 {
            return;
        }
        self.flag_fight(e.ship, target);
        self.camera_event(k, target, b, a);
        self.shot_camera(k, e.ship, Some(gun.shot), a, b);
        let [main, side] = gun.looks;
        self.vis = Vis {
            from: e.ship,
            effect: main,
            palette: gun.palette,
            sound: main != ShotEffect::NoGraph,
        };
        self.shot_hits.clear();
        match gun.shot {
            Shot::Chain(c) => self.chain(e, target, c, r2, k),
            Shot::Splash => {
                self.hit(e, target, 1.0, None, true, k);
                // Побочные — от цели: у 58 вспышки `Nine` со своим звуком, у 59 только число.
                self.vis.from = target;
                self.vis.sound = side != ShotEffect::NoGraph;
                self.vis.effect = side;
                for t in self.near(b, gun.radius2 * gun.radius2, k, &[e.ship, target]) {
                    self.hit(e, t, 1.0, None, false, k);
                }
            }
            Shot::Area => {
                // Вокруг стрелка: у 62 блок 12, у 63 только число, а на самом стрелке — кольцо блока 13 со звуком. Звук попадания — у первого.
                self.area_flash(e, e.ship, gun, k);
                self.vis.effect = side;
                self.vis.sound = side != ShotEffect::NoGraph;
                for t in self.near(a, r2, k, &[e.ship]) {
                    self.hit(e, t, 1.0, None, t == target, k);
                    self.vis.sound = false;
                }
                // Площадь вокруг стрелка не отражается.
                self.shot_hits.clear();
            }
            Shot::Exploder => {
                if self.hit(e, target, 1.0, None, true, k) {
                    self.area_flash(e, target, gun, k);
                    let mut rays = Vec::new();
                    self.explode(e, target, gun, k, &mut rays);
                    self.sum_rays(&rays);
                }
            }
            _ => {
                self.hit(e, target, 1.0, None, true, k);
            }
        }
        self.reflect(e, k);
    }

    /// Отражение: первая поражённая выстрелом цель с действующим артефактом защиты (вид 19) —
    /// шанс на каждый `1 − К`, поглощённое импульсными щитами — всегда. Стрелок получает от неё прямое попадание того же
    /// орудия готовым уроном, без окна и защиты, но с остальными множителями; повторного отражения нет.
    fn reflect(&mut self, e: &Ev, k: usize) {
        const ART_DEF: u8 = 19;
        let hits = std::mem::take(&mut self.shot_hits);
        let Some((t, dmg, arts)) = hits.into_iter().find_map(|(t, d)| {
            let n = self.w.active_artifacts(self.work.get(&t)?, ART_DEF);
            (n > 0).then_some((t, d, n))
        }) else {
            return;
        };
        let Some(b) = self.work.get(&t) else {
            return;
        };
        let k_def = defense_k_of(self.w, b);
        // `Random > К` общего генератора процесса: у движка — свой выбор по номерам, без тяг мира.
        let lucky = dmg < 0
            || (0..arts as u32).any(|n| self.system_luck([e.ship, t, (k as u32) << 8 | n]) > k_def);
        let it = self.fired_weapon(e).cloned();
        let (true, Some(it)) = (lucky && dmg != 0, it) else {
            return;
        };
        self.vis = Vis {
            from: t,
            effect: ShotEffect::NoGraph,
            palette: 0,
            sound: false,
        };
        let ready = Ready::Fixed(dmg.saturating_abs());
        if !self.dead.contains_key(&e.ship) {
            self.hit_by(t, &it, e.ship, 1.0, ready, true, k);
        }
        self.shot_hits.clear();
    }

    fn system_luck(&self, salt: [u32; 3]) -> f64 {
        let mut x = self.seed ^ self.w.day.wrapping_mul(0x9E37_79B9);
        for s in salt {
            x = (x ^ s).wrapping_mul(0x85EB_CA6B).rotate_left(13);
        }
        x ^= x >> 16;
        f64::from(x.wrapping_mul(0xC2B2_AE35)) / 4_294_967_296.0
    }

    /// Корабли в космосе на шаге `k` в квадрате радиуса `r2` от точки `p`, кроме `skip`, по порядку списка.
    fn near(&self, p: (f64, f64), r2: f64, k: usize, skip: &[ShipId]) -> Vec<ShipId> {
        self.order
            .iter()
            .copied()
            .filter(|id| !skip.contains(id))
            .filter(|&id| {
                self.at(id, k)
                    .is_some_and(|q| (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2) <= r2)
            })
            .collect()
    }

    /// Корабль, каким он стал к этому шагу боя: копия боя, иначе мир.
    pub(crate) fn now(&self, id: ShipId) -> Option<&Ship> {
        self.work.get(&id).or_else(|| self.w.ships.get(&id))
    }

    /// Враждебен ли корабль `t` стрелку `a` (отношение стрелка к нему < 10) — на этом шаге, с сегодняшними попаданиями.
    fn hostile(&self, a: ShipId, t: ShipId) -> bool {
        match (self.now(a), self.now(t)) {
            (Some(a), Some(t)) => relation(&self.view(), a, t) < self.w.rules.balance.hits.hostile,
            _ => false,
        }
    }

    /// Цепной выстрел и его числа: у первой цели число своё, а цвет — от последнего
    /// попадания всей цепи; нанесло оно 0 — числа над первой целью нет.
    fn chain(&mut self, e: &Ev, first: ShipId, c: u8, r2: f64, k: usize) {
        // Первое попадание обрывает цепь только гибелью цели; перескок — побочное попадание, его обрывает и урон 0.
        if self.hit(e, first, 1.0, None, true, k) {
            return;
        }
        let head = self.last_shot;
        let last = self.chain_hops(e, (first, head), c, r2, k);
        if let (Some(n), Some((t, dmg))) = (head, last)
            && (t != first || dmg <= 0)
        {
            self.out.tints.insert(n, if dmg > 0 { t } else { 0 });
        }
    }

    fn last_damage(&self) -> i32 {
        self.last_shot.map_or(0, |n| self.out.shots[n].damage)
    }

    /// Перескоки цепи к ближайшему враждебному стрелку кораблю в сужающемся радиусе от первой цели (`head` — её номер и
    /// луч). Итог — цель и урон последнего попадания; `None` — после первого их не было.
    fn chain_hops(
        &mut self,
        e: &Ev,
        head: (ShipId, Option<usize>),
        c: u8,
        r2: f64,
        k: usize,
    ) -> Option<(ShipId, i32)> {
        let c = f64::from(c.max(1));
        let (mut radius2, mut scale) = (r2, 1.0);
        let (mut last, mut ray) = head;
        let mut hit = vec![last];
        let mut done = None;
        for _ in 1..c as usize {
            // Код события снял орудие со стрелка: попаданий больше нет, последнее — прежнее, и цвет числа — от него.
            if self.fired_weapon(e).is_none() {
                return done;
            }
            radius2 *= c / (c + self.w.rules.balance.combat.chain_factor);
            scale -= 1.0 / (c + 1.0);
            if radius2 <= 0.0 || scale <= 0.0 {
                return done;
            }
            let Some(from) = self.at(last, k) else {
                return done;
            };
            let mut skip = hit.clone();
            skip.push(e.ship);
            // После радиуса и враждебности — пары под маскировкой, в порядке списка звезды.
            let cands: Vec<ShipId> = self
                .near(from, radius2, k, &skip)
                .into_iter()
                .filter(|&t| self.hostile(e.ship, t))
                .collect();
            let mut open = Vec::new();
            for t in cands {
                if !self.cloaked_pair(e.ship, t) {
                    open.push(t);
                }
            }
            let next = open.into_iter().min_by(|&x, &y| {
                let d = |t: ShipId| {
                    self.at(t, k).map_or(f64::MAX, |q| {
                        (q.0 - from.0).powi(2) + (q.1 - from.1).powi(2)
                    })
                };
                d(x).total_cmp(&d(y))
            });
            let Some(t) = next else {
                self.vis.from = last;
                self.vis.sound = false;
                self.hit(e, last, scale - 1.0 / (c + 1.0), None, true, k);
                let dmg = self.last_damage();
                // Своего эффекта у лишнего попадания нет: урон — к числу этого корабля.
                if let (Some(n), Some(m)) = (ray, self.last_shot)
                    && n < m
                    && m + 1 == self.out.shots.len()
                    && let Some(extra) = self.out.shots.pop()
                {
                    self.out.shots[n].damage += extra.damage;
                    self.out.shots[n].killed |= extra.killed;
                }
                return Some((last, dmg));
            };
            hit.push(t);
            self.vis.from = last;
            self.vis.sound = false;
            last = t;
            let go_on = self.hit_alive(e, t, scale, k);
            ray = self.last_shot;
            done = Some((t, self.last_damage()));
            if !go_on {
                return done;
            }
        }
        done
    }

    /// Перескок цепи: `true`, если цель жива и урон был.
    fn hit_alive(&mut self, e: &Ev, t: ShipId, scale: f64, k: usize) -> bool {
        let before = self.hp(t);
        let died = self.hit(e, t, scale, None, false, k);
        !died && self.hp(t) < before
    }

    /// Взрыв погибшего `d`: корабли звезды по порядку списка в радиусе второго урона, враждебные стрелку, —
    /// побочное попадание того же орудия готовым уроном `Round(0,1 · масса погибшего)`. Погибший от взрыва взрывается сразу, целиком, и лишь затем обход идёт
    /// дальше. `rays` — номера лучей взрыва по порядку.
    fn explode(&mut self, e: &Ev, d: ShipId, gun: &Gun, k: usize, rays: &mut Vec<usize>) {
        let Some(s) = self.work.get(&d) else {
            return;
        };
        let pos = self.last_pos(d, k);
        let dmg = rd(self.w.rules.balance.combat.explosion_mass * self.w.ship_mass(s));
        let r2 = gun.radius2 * gun.radius2;
        for t in self.order.clone() {
            // «В космосе и жив» — на этот миг: вложенный взрыв мог его убить.
            let near = t != e.ship
                && t != d
                && self
                    .at(t, k)
                    .is_some_and(|q| (q.0 - pos.0).powi(2) + (q.1 - pos.1).powi(2) <= r2);
            // После радиуса и враждебности — пара под маскировкой пропускается.
            if !near || !self.hostile(e.ship, t) || self.cloaked_pair(e.ship, t) {
                continue;
            }
            // Луч — от взорвавшегося к задетому, со звуком выстрела у каждого.
            self.vis.from = d;
            let died = self.hit(e, t, 1.0, Some(dmg), false, k);
            rays.extend(self.last_shot);
            if died {
                self.area_flash(e, d, gun, k);
                self.explode(e, t, gun, k, rays);
            }
        }
    }

    /// «Область» орудия мода с выстрелом `Exploder`: вспышка на корабле `at` —
    /// на погибшей цели выстрела, затем на том, чей взрыв убил следующего. У вида 61 её нет.
    fn area_flash(&mut self, e: &Ev, at: ShipId, gun: &Gun, k: usize) {
        let Some(effect) = self.fired_weapon(e).and_then(|it| self.w.weapon_area(it)) else {
            return;
        };
        self.out.shots.push(Hit {
            step: k,
            from: at,
            to: at,
            to_kind: mv_film::TO_SHIP,
            effect,
            palette: gun.palette,
            damage: 0,
            killed: false,
            sound: true,
        });
    }

    /// Числа взрыва вида 61: у корабля, задетого несколькими взрывами цепочки, сумма урона и
    /// признак гибели — на последнем луче к нему, у прежних — 0; последнее попадание без урона — числа нет.
    fn sum_rays(&mut self, rays: &[usize]) {
        let mut sums: BTreeMap<ShipId, (usize, i32)> = BTreeMap::new();
        for &n in rays {
            let h = self.out.shots[n];
            let Some((prev, sum)) = sums.insert(h.to, (n, h.damage)) else {
                continue;
            };
            self.out.shots[prev].damage = 0;
            let total = sum + h.damage;
            self.out.shots[n].damage = total;
            sums.insert(h.to, (n, total));
            self.out.tints.remove(&prev);
            if h.damage <= 0 && total > 0 {
                self.out.tints.insert(n, 0);
            }
        }
    }

    /// Положение погибшего на шаге гибели (из плана).
    pub(crate) fn last_pos(&self, id: ShipId, k: usize) -> (f64, f64) {
        let s = self.work.get(&id);
        let fallback = s.map_or((0.0, 0.0), |s| (s.x, s.y));
        match self.plans.get(&id) {
            Some(p) => {
                let n = self.walked(id, k).min(p.stop).min(p.nodes.len());
                self.path_point(id, p, n)
            }
            None => fallback,
        }
    }

    /// Жар звезды, пункт 5 шага: живой корабль в космосе ближе радиуса урона `R` получает
    /// `Д = max((1 − r/R) · 100 · м, 1)` (доминатор — 30 вместо 100), за каждый действующий артефакт вида 13 `× 0,5` (усиленный — `× 0,25`);
    /// `прочность := max(прочность − Round(Д), 0)`. Ноль — гибель без выпадения, у боссов доминаторов
    /// остаётся 1. Бак пополняется на `min(5, ёмкость − запас)`. Перехватчики на корабле снимаются: заходов := 0 до удара
    /// того же шага, источник остаётся до расхода энергии. Тяг нет. Масштаб `м` — правило партии «урон звезды».
    fn heat(&mut self, k: usize) {
        let radius = self.radius;
        let m = self.w.rule_mult(7);
        if radius <= 0.0 {
            return;
        }
        for id in self.order.clone() {
            // Шаг жара — по счётчику `С = k + 1`: корабль прошёл `k` шагов.
            let Some(p) = self.at(id, k) else {
                continue;
            };
            let r = p.0.hypot(p.1);
            if r >= radius {
                continue;
            }
            if self.w.god(id) || self.stands_still(id) {
                continue;
            }
            let boss = self.w.ai.bosses.contains(&id);
            let Some(s) = self.work.get_mut(&id) else {
                continue;
            };
            let base = if dominator(s) {
                self.w.rules.balance.hits.dom_heat
            } else {
                self.w.rules.balance.hits.heat
            };
            let far = r24(1.0 - r24(r24(r) / radius));
            let mut d = r24(r24(far * base) * m).max(1.0);
            let arts = self.w.active_artifacts(s, 13);
            if arts > 0 {
                // Усиливает корпус, а не двигатель.
                let protection = self.w.art_value(
                    World::amplified_by(s, 13, HULL),
                    ("kArtPowerSunProtection", 0.5),
                    ("kArtPowerSunProtectionEx", 0.25),
                );
                for _ in 0..arts {
                    d = r24(d * r24(1.0 - protection));
                }
            }
            // Событие 6 кораблю: итог отнимается, не ниже 0; отрицательный прибавляет прочность.
            self.flag_fight(0, id);
            let star = star_ref(self.star);
            let dmg = self.event(id, Fire::new(ON_TAKING_DAMAGE, star.clone(), none(), rd(d)));
            let Some(s) = self.work.get_mut(&id) else {
                continue;
            };
            s.ai.swarm.0 = 0;
            s.ai.swarm_paid = false;
            let (mut damage, mut killed) = (0, false);
            if let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
                let after = (h.hp - dmg).max(0);
                damage = h.hp - after;
                h.hp = after;
                if after == 0 {
                    if boss {
                        h.hp = 1;
                        damage -= 1;
                    } else {
                        killed = true;
                    }
                }
            }
            if let Some(t) = s
                .gear
                .equipment
                .iter_mut()
                .find(|i| i.kind == crate::speed::TANK && i.installed)
            {
                let add = self
                    .w
                    .rules
                    .balance
                    .hits
                    .fuel
                    .min(u32::from(t.cap).saturating_sub(t.fuel));
                t.fuel += add;
                if add > 0 {
                    self.out.refuel.push((id, add));
                }
            }
            let ship = id;
            if damage > 0 {
                let hp = crate::targets::hull_hp(s).unwrap_or(0);
                self.out.struck.push((id, hp));
            }
            self.out.events.push((
                k,
                EventKind::StarHeat {
                    ship,
                    damage,
                    killed,
                },
            ));
            if killed {
                s.ai.death_cause = crate::aidata::DEATH_SUN;
                self.fried(id);
                // Событие 61 после `прочность := 0`, если в галактике есть игрок.
                if self.w.ships.values().any(|s| self.w.is_player_ship(s)) {
                    self.event(id, Fire::new(ON_DEATH, none(), star, 0));
                }
                self.perish(id, k);
            }
        }
    }

    /// Сгорел у звезды: +1 каждому игроку звезды, к которому
    /// погибший враждебен, если игрок — цель его приказа, его «враг» при пустом приказе, посадке или прыжке, либо сам его
    /// атакует: орудием, перехватчиками, шоком или кислотой.
    fn fried(&mut self, v: ShipId) {
        let Some(b) = self.work.get(&v) else {
            return;
        };
        let hunted = |p: &Ship| {
            let o = &b.order;
            (o.kind == OrderKind::Follow && o.obj == p.id)
                || (o.kind == OrderKind::Land && o.obj == p.id | OBJ_SHIP_BIT)
                || (b.ai.enemy == p.id
                    && matches!(o.kind, OrderKind::None | OrderKind::Land | OrderKind::Jump))
        };
        let attacks = |p: &Ship| {
            let mut guns = p.gear.equipment.iter();
            guns.any(|i| i.target == (TARGET_SHIP, v))
                || (crate::flagship::under_swarm(b) && b.ai.swarm.1 == p.id)
                || b.ai.effects.iter().any(|e| {
                    matches!(e.kind, crate::effects::SHOCK | crate::effects::ACID)
                        && e.source == p.id
                })
        };
        let who: Vec<ShipId> = self
            .work
            .values()
            .filter(|p| p.id != v && crate::death::human(p))
            .filter(|p| hunted(p) || attacks(p))
            .filter(|p| self.hostile(v, p.id))
            .map(|p| p.id)
            .collect();
        for p in who {
            self.out
                .ach_stats
                .push((p, crate::achievements::Stat::Fried, 1));
        }
    }

    /// Прочность корпуса копии.
    pub(crate) fn hp(&self, id: ShipId) -> i32 {
        self.work
            .get(&id)
            .and_then(crate::targets::hull_hp)
            .unwrap_or(0)
    }
}

impl Fight<'_> {
    /// Одно попадание (раздел 4) орудия события `e` по кораблю `t`: масштаб значения (цепь), фиксированный урон
    /// (взрыв), прямое или побочное. Возвращает, погибла ли цель.
    fn hit(
        &mut self,
        e: &Ev,
        t: ShipId,
        scale: f64,
        fixed: Option<i32>,
        direct: bool,
        k: usize,
    ) -> bool {
        // Код события мог снять орудие со стрелка посреди выстрела: попадания нет, и луч прежнего — не его.
        self.last_shot = None;
        // По погибшему выстрел ничего не делает.
        if self.dead.contains_key(&t) {
            return false;
        }
        let Some(it) = self.fired_weapon(e).cloned() else {
            return false;
        };
        let ready = fixed.map_or(Ready::No, Ready::Fixed);
        self.hit_by(e.ship, &it, t, scale, ready, direct, k)
    }

    /// То же орудием `it` от имени корабля `from` — у отражения это не хозяин орудия.
    #[allow(clippy::too_many_arguments)]
    fn hit_by(
        &mut self,
        from: ShipId,
        it: &GearItem,
        t: ShipId,
        scale: f64,
        ready: Ready,
        direct: bool,
        k: usize,
    ) -> bool {
        self.last_shot = None;
        if t == from {
            return false;
        }
        let bits = self.w.gun_marks(it);
        let ready = match ready {
            Ready::Fixed(_) if bits & mark::UNDEFENDABLE != 0 => Ready::No,
            r => r,
        };
        let (Some(a), Some(b)) = (self.work.get(&from).cloned(), self.work.get(&t).cloned()) else {
            return false;
        };
        // Реакция на атаку — раньше ранних выходов: кого доминатор «врагом» не берёт, решает она сама.
        if direct {
            self.react(&a, &b);
        }
        // Ранние выходы урона: доминатор той же серии и фракции своему урона не наносит; побочное — «невраждебному» кораблю рас,
        // пиратов и транклюкатору; маскировка — побочное между игроком и доминатором, на которого она действует. Выходы
        // стоят после значения урона: тяга значения и `U` артефактов стрелка у цели уже сделаны.
        if self.harmless(&a, &b, direct) {
            if ready == Ready::No {
                let (min, max) = damage_bounds(self.w, &a, it);
                let mods = (self.w).weapon_mods(it.kind, &it.name, gun_modules(it));
                let arms = Arms {
                    kind: it.kind,
                    min,
                    max,
                    mods: &mods,
                };
                self.void_roll(Some(&a), &arms, &b, true);
            } else {
                // Готовый урон: значения нет, но `U` артефактов стрелка у цели уже сделаны.
                let mut rng = ShipRng(b.ai.rng);
                let bits = bits | mark::UNDEFENDABLE;
                let _ = shooter_artifacts(self.w, &a, Some(it), bits, 0.0, &mut rng);
                if let Some(s) = self.work.get_mut(&t) {
                    s.ai.rng = rng.0;
                }
            }
            return false;
        }
        // Попадание игрока по доминатору, дошедшее до тяг урона, раскрывает серию.
        self.hit_reveal(&a, &b);
        self.script_marks(&a, &b, true);
        let mut rng = ShipRng(b.ai.rng);
        let dist = {
            let (pa, pb) = (self.last_pos(a.id, k), self.last_pos(t, k));
            ((pa.0 - pb.0).powi(2) + (pa.1 - pb.1).powi(2)).sqrt()
        };
        let dmg = match ready {
            Ready::Fixed(x) => {
                let bits = bits | mark::UNDEFENDABLE;
                let y = shooter_artifacts(self.w, &a, Some(it), bits, f64::from(x), &mut rng);
                let v = f64::from((y as f32).round_ties_even());
                self.raw.set(v as i32);
                let v =
                    self.finish_damage(Some(&a), &b, (dist, direct), &mut rng, v, (bits, false));
                self.signed.set(v);
                v.max(0)
            }
            Ready::No => self.value(&a, it, &b, (scale, dist, direct), &mut rng),
        };
        let (raw, signed) = (self.raw.get(), self.signed.get());
        self.shot_hits.push((t, signed));
        let scan = direct && self.scan_hit(&a, &b, dist);
        // Метки попадания: у заданного урона — ещё Undefendable; событие 10 стрелку, 12 —
        // цели. Для износа цели: замедления Decelerate, DecelerateA и DecelerateAEx — по `I[5, 15]`
        // каждое; сканерный случай ReduceEngine — прямое попадание, сканер стрелка годен и не слабее защиты цели, цель в
        // дальности радара, двигатель цели цел.
        let bits = bits
            | decelerate_marks(self.w, &a, it, bits)
            | if ready != Ready::No {
                mark::UNDEFENDABLE
            } else {
                0
            };
        let bits = self.damage_event(
            from,
            Fire::new(ON_WEAPON_SHOT2, sref(t), iref(it.id), bits as i32),
            t,
            &mut rng,
        ) as u32;
        let bits = self.damage_event(
            t,
            Fire::new(ON_GETTING_WEAPON_HIT, sref(from), iref(it.id), bits as i32),
            t,
            &mut rng,
        ) as u32;
        let marks = Marks::of_bits(bits, scan, self.engine_ok(t), raw, 0);
        let (damage, killed) = self.take(from, t, dmg, marks, k, &mut rng);
        // Причина — самая ранняя за день: разбитого скриптом бьют ещё раз.
        if killed
            && let Some(b) = self.work.get_mut(&t)
            && b.ai.death_cause == 0
        {
            b.ai.death_cause = crate::aidata::DEATH_BEAM;
        }
        // Метка — из описания орудия, а не итоговая; с обеими растут оба счётчика.
        let own = self.w.gun_class_marks(it);
        for (m, key) in [(mark::ENERGY, "ENERGY"), (mark::SPLINTER, "SPLINTER")] {
            if killed && own & m != 0 {
                self.weapon_kill(from, key);
            }
        }
        self.out.shots.push(Hit {
            step: k,
            from: self.vis.from,
            to: t,
            to_kind: mv_film::TO_SHIP,
            effect: self.vis.effect,
            palette: self.vis.palette,
            damage,
            killed,
            sound: self.vis.sound,
        });
        self.last_shot = Some(self.out.shots.len() - 1);
        killed
    }

    pub(crate) fn script_strike(
        &mut self,
        from: ShipId,
        t: ShipId,
        gun: &GearItem,
        direct: bool,
        k: usize,
    ) -> i32 {
        self.vis = Vis {
            from,
            effect: ShotEffect::NoGraph,
            palette: 0,
            sound: false,
        };
        self.shot_hits.clear();
        self.hit_by(from, gun, t, 1.0, Ready::No, direct, k);
        let taken = self.last_shot.map_or(0, |n| self.out.shots[n].damage);
        let absorbed = self.shot_hits.last().map_or(0, |h| h.1.min(0));
        self.shot_hits.clear();
        if taken > 0 { taken } else { absorbed }
    }

    /// Признаки боя для функции скриптов `Hit` от попадания `a` по `b`: корабль скрипта
    /// попал по игроку; по кораблю скрипта попал игрок, а при `allies` — и корабль с напарником-игроком или дрон игрока.
    /// Ставятся до множителей урона; привязкам самих игроков — нет; снимает их только скрипт.
    pub(crate) fn script_marks(&mut self, a: &Ship, b: &Ship, allies: bool) {
        use crate::death::human;
        if a.id == b.id || self.w.ai.scripts.scripts.is_empty() {
            return;
        }
        let master = a.ai.drone.as_ref().map_or(0, |d| d.master);
        let ours = human(a)
            || allies
                && [a.ai.partner, master]
                    .iter()
                    .any(|&id| id != 0 && self.now(id).is_some_and(human));
        // Корабль, чья привязка отмечается, и какой признак: «попал по игроку» или «по нему попал игрок».
        let (ship, by_ship) = match (human(b), human(a)) {
            (true, false) => (a.id, true),
            (false, _) if ours => (b.id, false),
            _ => return,
        };
        let scripts = &mut self.w.ai.scripts.scripts;
        for r in (scripts.iter_mut().flat_map(|s| &mut s.ships)).filter(|r| r.ship == ship) {
            if by_ship {
                r.hit_player = true;
            } else {
                r.hit = true;
            }
        }
    }

    /// В момент кода события тяги цели уже совершены. Вложенный FireWeapon может
    /// расходовать тот же генератор. Продолжаем с его результата.
    fn damage_event(&mut self, ship: ShipId, fire: Fire, target: ShipId, rng: &mut ShipRng) -> i32 {
        if !self.act_takes(ship, fire.ev, fire.param) {
            return fire.param;
        }
        if let Some(b) = self.work.get_mut(&target) {
            b.ai.rng = rng.0;
        }
        let answer = self.with_world(|w| w.ship_event(ship, fire.ev, fire.o1, fire.o2, fire.param));
        if let Some(b) = self.work.get(&target) {
            rng.0 = b.ai.rng;
        }
        answer
    }

    /// Сканерный случай прямого попадания: сканер `a` годен и не слабее защиты `b`, цель на расстоянии `dist`
    /// — в дальности радара `a`.
    pub(crate) fn scan_hit(&self, a: &Ship, b: &Ship, dist: f64) -> bool {
        let pct = f64::from(rd((1.0 - defense_k_of(self.w, b)) * 100.0));
        self.w.scan_power(a).is_some_and(|p| p >= pct) && dist <= self.w.radar_dist(a)
    }

    /// Двигатель корабля `t` надет и цел.
    pub(crate) fn engine_ok(&self, t: ShipId) -> bool {
        self.work.get(&t).is_some_and(|b| {
            b.gear
                .equipment
                .iter()
                .any(|i| i.kind == ENGINE && i.installed && !i.broken)
        })
    }

    /// Пара «стрелок — цель» исключена маскировкой; раскрытие проверки —
    /// в итог боя.
    pub(crate) fn cloaked_pair(&mut self, a: ShipId, b: ShipId) -> bool {
        let (Some(x), Some(y)) = (self.w.ships.get(&a), self.w.ships.get(&b)) else {
            return false;
        };
        crate::cloak::pair_cloaked(self.w, x, y, &mut self.out.reveals)
    }

    /// Попадание `a` по `b` урона не наносит — общее для выстрела, снаряда и урона из скрипта: доминатор той
    /// же серии (кроме программы 8 у стрелка), если по своей фракции скрипта они не различаются — её нет у обоих или
    /// тексты равны («Выход (а) точно»); побочное по «невраждебному», побочное через маскировку.
    pub(crate) fn harmless(&mut self, a: &Ship, b: &Ship, direct: bool) -> bool {
        (series_of(a).is_some()
            && series_of(a) == series_of(b)
            && crate::dom_program::program_on(a) != Some(8)
            && self.w.own_faction_text(a.id) == self.w.own_faction_text(b.id))
            || (!direct && (self.spared(a, b) || self.cloaked_pair(a.id, b.id)))
    }

    /// Попадание игрока `a` по доминатору `b`: у доминатора нет своей фракции скрипта, игрок в той же звезде,
    /// серия ещё не раскрыта — раскрыть.
    pub(crate) fn hit_reveal(&mut self, a: &Ship, b: &Ship) {
        let Some(c) = series_of(b).filter(|c| *c < 3) else {
            return;
        };
        let raw = self.w.ships.get(&a.id);
        let done = raw.is_none_or(|p| p.ai.chameleon_revealed[usize::from(c)])
            || self.out.reveals.contains(&(a.id, c));
        if done || !raw.is_some_and(|p| self.w.is_player_ship(p)) || a.star != b.star {
            return;
        }
        if self.w.own_script_faction(b.id) {
            return;
        }
        self.out.reveals.push((a.id, c));
    }

    /// Побочное попадание не наносит урона кораблям рас коалиции, пиратам и транклюкаторам, которые к стрелку не
    /// враждебны.
    pub(crate) fn spared(&self, a: &Ship, b: &Ship) -> bool {
        // «Рас или пиратов» — по владельцу, дрон — по виду.
        let kin = matches!(b.owner, 0..=4 | crate::ai::view::OWNER_PIRATES) || b.look.label == 5;
        kin && match (self.now(b.id), self.now(a.id)) {
            (Some(b), Some(a)) => relation(&self.view(), b, a) >= self.w.rules.balance.hits.hostile,
            _ => false,
        }
    }

    /// Значение урона до вычитания: окно по разности навыков (тяга `I` цели), защита и броня, сканерные
    /// множители (доминатор; метки ScanBonus, BonusToDamaged при прямом), ветвь «меньше 1» (`U` цели), хрупкость
    /// корпуса цели по классу орудия. `geo` — масштаб, расстояние, прямое ли попадание.
    fn value(
        &mut self,
        a: &Ship,
        it: &GearItem,
        b: &Ship,
        geo: (f64, f64, bool),
        rng: &mut ShipRng,
    ) -> i32 {
        let w = &*self.w;
        let (min, max) = damage_bounds(w, a, it);
        let mods = w.weapon_mods(it.kind, &it.name, gun_modules(it));
        let arms = Arms {
            kind: it.kind,
            min,
            max,
            mods: &mods,
        };
        self.value_of(Some(a), &arms, b, geo, rng, Some(it.id))
    }

    /// Расчёт значения урона по окну `arms`: `a` — стрелок; `ill` — множитель болезни стрелка; `weapon` — орудие стрелка: событие 1 `OnWeaponShot` после окна, «Бертора» и масштаба, до
    /// защиты.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn value_of(
        &mut self,
        a: Option<&Ship>,
        arms: &Arms,
        b: &Ship,
        geo: (f64, f64, bool),
        rng: &mut ShipRng,
        weapon: Option<u32>,
    ) -> i32 {
        let (scale, dist, direct) = geo;
        let d = a.map_or(0, |a| buy::skill_of(self.w, a, 0)) - buy::skill_of(self.w, b, 1);
        let (lo, hi) = damage_window(d, arms.min, arms.max);
        let mut x = rd(r24(f64::from(rng.int(lo, hi)) * scale));
        // Блазер рядом с аурой «Бертора»: `Round(x · 1,25)`.
        // У ракеты этот множитель уже записан в уроне при пуске.
        if let (Some(a), Some(_)) = (a, weapon)
            && self.near_aura(a, self.step.get()) == Some(0)
        {
            self.out.aura(a.id, 0, self.step.get());
            x = rd(f64::from(x) * self.w.rules.balance.combat.blazer_aura);
        }
        if let (Some(a), Some(wid)) = (a, weapon) {
            x = self.damage_event(
                a.id,
                Fire::new(ON_WEAPON_SHOT, sref(b.id), iref(wid), x),
                b.id,
                rng,
            );
        }
        let w = &*self.w;
        let kdef = r24(defense_k_of(w, b));
        let bits = weapon_marks(&self.w.rules.shop.guns, arms.kind, arms.mods);
        let undefendable = bits & mark::UNDEFENDABLE != 0;
        // Импульсные щиты цели: `К · x` защиты — `(0,5 · К + 0,5) · x`.
        let shields = !undefendable && crate::flagship::shields_on(b);
        let kx = if shields {
            let share = w.rules.balance.combat.shield_share;
            r24(r24(share * kdef) + r24(1.0 - share))
        } else {
            kdef
        };
        let y = if undefendable {
            f64::from(x)
        } else {
            r24(r24(kx * f64::from(x)) - armor_of(w, b))
        };
        // Артефакты стрелка — после `y`, до `урон₀ = Round(y)`; у снаряда без орудия их нет.
        let y = match (a, weapon) {
            (Some(a), Some(wid)) => shooter_artifacts(
                w,
                a,
                a.gear.equipment.iter().find(|i| i.id == wid),
                bits,
                y,
                rng,
            ),
            _ => y,
        };
        let v = f64::from((y as f32).round_ties_even());
        self.raw.set(v as i32);
        let v = self.finish_damage(a, b, (dist, direct), rng, v, (bits, shields));
        self.signed.set(v);
        v.max(0)
    }

    /// Тяги обнулённого попадания: значение урона `I` из генератора цели по окну `arms` и, у
    /// орудия, `U` артефактов стрелка; дальше тяг нет.
    pub(crate) fn void_roll(&mut self, a: Option<&Ship>, arms: &Arms, b: &Ship, weapon: bool) {
        let d = a.map_or(0, |a| buy::skill_of(self.w, a, 0)) - buy::skill_of(self.w, b, 1);
        let (lo, hi) = damage_window(d, arms.min, arms.max);
        let mut rng = ShipRng(self.work.get(&b.id).map_or(b.ai.rng, |s| s.ai.rng));
        let _ = rng.int(lo, hi);
        if let (Some(a), true) = (a, weapon) {
            let bits = weapon_marks(&self.w.rules.shop.guns, arms.kind, arms.mods);
            let _ = shooter_artifacts(self.w, a, None, bits, 0.0, &mut rng);
        }
        if let Some(s) = self.work.get_mut(&b.id) {
            s.ai.rng = rng.0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_damage(
        &mut self,
        a: Option<&Ship>,
        b: &Ship,
        (dist, direct): (f64, bool),
        rng: &mut ShipRng,
        mut v: f64,
        (bits, shields): (u32, bool),
    ) -> i32 {
        let w = &*self.w;
        let kdef = r24(defense_k_of(w, b));
        let pct = f64::from(rd(r24(r24(1.0 - kdef) * 100.0)));
        if let Some(a) = a
            && let Some(power) = self.w.scan_power(a)
            && dist <= self.w.radar_dist(a)
        {
            // Побочное попадание и перескок цепи прибавки не получают.
            if direct && dominator(a) && power > pct {
                v = r24(v * r24(1.0 + r24(r24(power - pct) / 100.0)));
            }
            if direct && power >= pct {
                if bits & (1 << 13) != 0 {
                    v = r24(v * w.rules.balance.combat.direct_bonus);
                }
                if bits & (1 << 14) != 0
                    && let Some(h) = b.gear.equipment.iter().find(|i| i.kind == HULL)
                {
                    let lost = r24(1.0 - r24(f64::from(h.hp) / f64::from(h.size.max(1))));
                    v = r24(v * r24(1.0 + r24(w.rules.balance.combat.damaged_bonus * lost)));
                }
            }
        }
        // Защитные артефакты цели — по меткам, а не по классу хрупкости.
        for (m, class) in [(mark::ENERGY, 0), (mark::MISSILE, 1)] {
            if bits & m != 0 {
                v = target_artifacts(w, b, class, v, rng);
            }
        }
        // Больной игрок-стрелок: `U` генератора цели.
        if a.is_some_and(shaky) {
            v = r24(v * rng.unit());
        }
        if v < 1.0 {
            v = if rng.unit() < self.w.rules.balance.combat.low_damage {
                1.0
            } else {
                self.w.rules.balance.hits.small
            };
        }
        // Келлер рядом с аурой «Бертора»: урон по нему `× 0,8`.
        if self.near_aura(b, self.step.get()) == Some(1) {
            self.out.aura(b.id, 1, self.step.get());
            v = r24(v * w.rules.balance.combat.keller_aura);
        }
        // Меток нет ни одной — после сценария — среднее трёх классов.
        let fragility = if bits == 0 {
            let hull = b.gear.equipment.iter().find(|i| i.kind == HULL);
            hull.map_or(1.0, |h| crate::ai::power::fragility(w, h))
        } else {
            hull_fragility(w, b, marks_class(bits))
        };
        let mut v = r24(v * fragility);
        // Усиление: своё у цели делит, у стрелка умножает на `1 + сила/100` (при силе > 0,01).
        let boost = |s: &Ship| f64::from(crate::effects::effect(s, crate::effects::BOOST));
        if boost(b) > 0.01 {
            v = r24(v / r24(1.0 + r24(boost(b) / 100.0)));
        }
        if let Some(a) = a
            && boost(a) > 0.01
        {
            v = r24(v * r24(1.0 + r24(boost(a) / 100.0)));
        }
        // Босс вне видимости игрока: после 20 суток «невидимости» урон вдвое.
        if w.ai.bosses.contains(&b.id)
            && !self.player_out()
            && b.ai.no_player_days > w.rules.balance.combat.boss_days
        {
            v *= self.w.rules.balance.combat.boss_defense;
        }
        v = r24(v * r24(boss_hit_multiplier(w, a, b)));
        // Корабль, телепортирующийся в другую звезду, — урон 0.
        if teleporting_away(b) {
            return 0;
        }
        if shields && absorbed(kdef, rng) {
            return -rd(v).max(0);
        }
        rd(v)
    }

    #[allow(clippy::too_many_arguments)]
    fn scripted_hit(
        &mut self,
        t: ShipId,
        shooter: ShipId,
        missile: u32,
        raw: i32,
        bits: u32,
        direct: bool,
        k: usize,
    ) -> i32 {
        let Some(b) = self.work.get(&t).cloned() else {
            return 0;
        };
        let a = self.work.get(&shooter).cloned();
        let mut scan = false;
        let mut distance = f64::INFINITY;
        if let Some(a) = &a {
            if direct {
                self.react(a, &b);
            }
            if self.harmless(a, &b, direct) {
                return 0;
            }
            self.hit_reveal(a, &b);
            if direct {
                distance = (a.x - b.x).hypot(a.y - b.y);
                scan =
                    self.w.scan_power(a).is_some_and(|p| {
                        p >= f64::from(rd((1. - defense_k_of(self.w, &b)) * 100.))
                    }) && distance <= self.w.radar_dist(a);
            }
            self.script_marks(a, &b, true);
        }
        let mut rng = ShipRng(b.ai.rng);
        let shields = bits & mark::UNDEFENDABLE == 0 && crate::flagship::shields_on(&b);
        let d = self.finish_damage(
            a.as_ref(),
            &b,
            (distance, direct),
            &mut rng,
            f64::from(raw),
            (bits, shields),
        );
        if d <= 0 {
            if let Some(target) = self.work.get_mut(&t) {
                target.ai.rng = rng.0
            }
            return d;
        }
        let engine = b
            .gear
            .equipment
            .iter()
            .any(|i| i.kind == ENGINE && i.installed && !i.broken);
        let marks = Marks::of_bits(bits, scan, engine, raw, missile);
        self.take(shooter, t, d, marks, k, &mut rng).0
    }

    /// Убийство попаданием орудия или ракеты игрока `shooter`; урон
    /// скрипта и взрывы сюда не входят.
    pub(crate) fn weapon_kill(&mut self, shooter: ShipId, key: &'static str) {
        if self.work.get(&shooter).is_some_and(crate::death::human) {
            self.out.ach.push((shooter, key, 1));
        }
    }

    /// Вычитание урона и что ещё делает попадание; урон партии — с отладочным множителем
    /// [`World::dev_scaled`]: смертельное — корпус 0 и гибель; иначе `I[0, 2]` и `I[5, 15]` за каждую метку замедления — мощность двигателя; у
    /// доминатора — куски узлов, у прочих, кроме транклюкатора, — износ снаряжения; метка Drain — прочность стрелку. Тяги — генератора
    /// цели `rng`. Возвращает снятый урон и погибла ли цель. Прочность цели не проверяется: погибший раньше или от кода события внутри этого попадания гибнет целиком ещё раз; выстрел по
    /// погибшему отсекают вызывающие.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn take(
        &mut self,
        shooter: ShipId,
        t: ShipId,
        dmg: i32,
        hit: Marks,
        k: usize,
        rng: &mut ShipRng,
    ) -> (i32, bool) {
        if self.falling.contains(&t) {
            return (0, false);
        }
        // Босс не гибнет вне видимости игрока (нет игрока партии в обычном космосе его звезды), Келлер — никогда.
        let boss = self.w.ai.bosses.contains(&t)
            && (crate::ai::keller::keller_id(self.w) == Some(t) || !self.player_out());
        let dmg = self.w.dev_scaled(shooter, t, dmg);
        let has_hull = self
            .work
            .get(&t)
            .is_some_and(|b| b.gear.equipment.iter().any(|i| i.kind == HULL));
        if !has_hull || dmg <= 0 {
            if let Some(b) = self.work.get_mut(&t) {
                b.ai.rng = rng.0;
            }
            return (0, false);
        }
        // События приложения урона: 3 атакующему, 7/8/9 цели по классу меток; итог ≤ 0
        // — урона нет.
        let src = if hit.missile != 0 {
            mref(hit.missile)
        } else {
            sref(shooter)
        };
        let mut dmg = dmg;
        if shooter != 0 {
            dmg = self.damage_event(
                shooter,
                Fire::new(ON_DEALING_DAMAGE, sref(t), none(), dmg),
                t,
                rng,
            );
        }
        let ev = if hit.bits & mark::MISSILE != 0 {
            ON_TAKING_DAMAGE_EN + 2
        } else if hit.bits & mark::SPLINTER != 0 {
            ON_TAKING_DAMAGE_EN + 1
        } else {
            ON_TAKING_DAMAGE_EN
        };
        dmg = self.damage_event(t, Fire::new(ev, src, none(), dmg), t, rng);
        let by_player = self.work.get(&shooter).is_some_and(crate::death::human);
        let Some(b) = self.work.get_mut(&t) else {
            return (0, false);
        };
        let dominator = b.owner == OWNER_DOMINATORS;
        let Some(h) = b.gear.equipment.iter_mut().find(|i| i.kind == HULL) else {
            b.ai.rng = rng.0;
            return (0, false);
        };
        let god = self.w.god(t);
        let non_lethal = hit.bits & mark::NON_LETHAL != 0;
        // Разбитого скриптом такое попадание оживляет: прочность := 1, если после событий урон ещё есть.
        if dmg > 0 && non_lethal && !boss && !god && h.hp < 1 {
            h.hp = 1;
            b.ai.rng = rng.0;
            self.rise(t);
            self.out.struck.push((t, 1));
            return (0, false);
        }
        // Режим бессмертия — урон 0.
        let dmg = if god {
            0
        } else if boss || non_lethal {
            dmg.min(h.hp - 1)
        } else {
            dmg
        };
        if dmg <= 0 {
            b.ai.rng = rng.0;
            return (0, false);
        }
        // «Царапина»: попадание игрока уроном ровно 1 — счётчик у цели +1; на 20
        // и дальше — ключ стрелку (разовое).
        if dmg == 1 && by_player {
            b.ai.scratches = b.ai.scratches.saturating_add(1);
            if b.ai.scratches >= self.w.rules.balance.hits.scratches {
                self.out.ach.push((shooter, "SCRATCHDAMAGE", 0));
            }
        }
        if h.hp - dmg <= 0 {
            let again = self.dead.contains_key(&t);
            // Смертельное попадание: события 4 атакующему и 61 цели с ещё целым корпусом, затем корпус 0; погибший остаётся в звезде до конца её
            // суток.
            b.ai.rng = rng.0;
            if shooter != 0 {
                self.event(
                    shooter,
                    Fire::new(ON_DEALING_FATAL_DAMAGE, sref(t), none(), 0),
                );
            }
            let o2 = if hit.missile != 0 {
                mref(hit.missile)
            } else {
                none()
            };
            // Код самих событий гибели уже добил цель — она погибла там.
            if !again && self.dead.contains_key(&t) {
                return (0, false);
            }
            self.event(t, Fire::new(ON_DEATH, sref(shooter), o2, 0));
            if !again && self.dead.contains_key(&t) {
                return (0, false);
            }
            if let Some(h) = self
                .work
                .get_mut(&t)
                .and_then(|b| b.gear.equipment.iter_mut().find(|i| i.kind == HULL))
            {
                h.hp = 0;
            }
            self.out.struck.push((t, 0));
            self.bury(t, k);
            if !self.out.hit_dead.contains(&t) {
                self.out.hit_dead.push(t);
            }
            self.on_kill(shooter, t, k, hit.scan && hit.tags & T_MORE_DROP != 0);
            // Высасывание — и при смертельном попадании, урон целиком.
            if hit.bits & mark::DRAIN != 0 {
                self.drain(shooter, dmg, k);
            }
            return (dmg, true);
        }
        h.hp -= dmg;
        let top = f64::from(h.size);
        let mut loss = rng.int(0, self.w.rules.balance.hits.loss);
        for _ in 0..hit.slows {
            loss += rng.int(
                self.w.rules.balance.hits.slow_min,
                self.w.rules.balance.hits.slow_max,
            );
        }
        if let Some(en) = b
            .gear
            .equipment
            .iter_mut()
            .find(|i| i.kind == ENGINE && i.installed)
        {
            en.out = (i32::from(en.out) - loss).clamp(0, 255) as u8;
        }
        // Износ снаряжения цели: `ш = remap(ур; 1 → 0,05, 0,1·П → 0,15)` (одинарная точность) × класс цели;
        // при Destruct — второй круг `F[5, 15] · класс₂ · 0,1`. Сканерный случай: «по снаряжению» с половиной и
        // двигателю общий износ `15 · ш`.
        let wears = (!dominator && b.ai.drone.is_none()).then(|| {
            let player = b.player.is_some() || b.human;
            let ranger = b.look.label == LABEL_RANGER && !player;
            let military = b.look.label == LABEL_MILITARY;
            let class = if ranger {
                self.w.rules.balance.hits.ranger
            } else if military {
                if b.ai.sub_kind == 1 {
                    self.w.rules.balance.hits.military * self.w.rules.balance.hits.special
                } else {
                    self.w.rules.balance.hits.military
                }
            } else {
                1.0
            };
            let class2 = if military {
                self.w.rules.balance.hits.military_second
            } else if ranger {
                self.w.rules.balance.hits.other_second
            } else {
                1.0
            };
            (
                player.then(|| crate::wear::intact_installed(b)),
                class,
                class2,
            )
        });
        if let Some((before, class, class2)) = wears {
            let c = &self.w.rules.balance.combat;
            let sh = f64::from(lerp_clamped(
                f64::from(dmg),
                1.0,
                c.wear_low,
                c.wear_threshold * top,
                c.wear_high,
            ) as f32);
            self.wear_round(t, sh * class, hit.reduce, rng);
            if hit.bits & mark::DESTRUCT != 0 {
                let c = &self.w.rules.balance.combat;
                let sh2 = rng.real(c.destruct_min, c.destruct_max) * class2 * c.destruct_scale;
                self.wear_round(t, sh2, hit.reduce, rng);
            }
            if let (Some(before), Some(b)) = (before, self.work.get(&t)) {
                for text in self.w.broken_in_battle(&before, b) {
                    self.out.broken.push((t, text));
                }
            }
        }
        if let Some(b) = self.work.get_mut(&t) {
            b.ai.rng = rng.0;
        }
        // У доминатора вместо износа — куски узлов: второй кусок — при сканерной метке
        // DropCargo; у босса «Террон» кусков нет.
        if dominator && self.w.ai.bosses[2] != t {
            self.node_chunks(t, k, hit.scan && hit.tags & T_DROP_CARGO != 0);
        }
        // Сканерная метка DropCargo — после износа, до состояний: у любой цели своя тяга `U` сброса груза.
        if hit.scan && hit.tags & T_DROP_CARGO != 0 {
            self.drop_cargo_hit(t, k);
        }
        // Состояния после износа.
        self.hit_effects(shooter, t, dmg, hit);
        let left = self.hp(t);
        self.out.struck.push((t, left));
        if hit.bits & mark::DRAIN != 0 {
            self.drain(shooter, dmg, k);
        }
        (dmg, false)
    }

    /// Состояния цели `t` от попадания: блок орудия и блок дроида `+0,1` в сканерном случае, шок `+0,2 · ур`
    /// (доминатор `0,12`), кислота `+1` (`0,66`), если броня корпуса больше текущей силы, магнит `+0,1 + 0,05 · max(0,
    /// урон₀ + броня)` (`0,07 + 0,075 · …`). Источник — стрелок. DropCargo — до них ([`Self::drop_cargo_hit`]).
    fn hit_effects(&mut self, shooter: ShipId, t: ShipId, dmg: i32, m: Marks) {
        use crate::effects::{
            ACID, BLOCK_DROID, BLOCK_WEAPON, MAGNET, SHOCK, add_effect_with, effect,
        };
        if m.tags == 0 {
            return;
        }
        let w = &*self.w;
        let avg = w.rules.hull_average_size;
        let Some(b) = self.work.get_mut(&t) else {
            return;
        };
        let dom = dominator(b);
        if m.scan && m.tags & T_BLOCK_W != 0 {
            add_effect_with(
                &w.rules.balance.decay,
                b,
                BLOCK_WEAPON,
                w.rules.balance.combat.block_weapon,
                shooter,
                avg,
            );
        }
        if m.scan && m.tags & T_BLOCK_D != 0 {
            add_effect_with(
                &w.rules.balance.decay,
                b,
                BLOCK_DROID,
                w.rules.balance.combat.block_droid,
                shooter,
                avg,
            );
        }
        if m.tags & T_SHOCK != 0 {
            let x = if dom {
                w.rules.balance.combat.dom_shock
            } else {
                w.rules.balance.combat.shock
            } * f64::from(dmg);
            add_effect_with(&w.rules.balance.decay, b, SHOCK, x, shooter, avg);
        }
        if m.tags & T_ACID != 0 {
            let armor = crate::ai::power::hull_armor(w, b);
            if f64::from(armor) > f64::from(effect(b, ACID)) {
                add_effect_with(
                    &w.rules.balance.decay,
                    b,
                    ACID,
                    if dom {
                        w.rules.balance.combat.dom_acid
                    } else {
                        w.rules.balance.combat.acid
                    },
                    shooter,
                    avg,
                );
            }
        }
        if m.tags & T_MAGNET != 0 {
            let base = (f64::from(m.raw) + armor_of(w, b)).max(0.0);
            let x = if dom {
                w.rules.balance.combat.dom_magnet_base
                    + w.rules.balance.combat.dom_magnet_rate * base
            } else {
                w.rules.balance.combat.magnet_base + w.rules.balance.combat.magnet_rate * base
            };
            add_effect_with(&w.rules.balance.decay, b, MAGNET, x, shooter, avg);
        }
    }

    /// Гибель в очереди на четверти и в конце суток: корабли с признаком «к уничтожению» по порядку списка —
    /// корпус 0, ссылки звезды снимаются; убийцы нет — ни наград, ни отношений, ни выпадения.
    pub(crate) fn queued_deaths(&mut self, ids: &[ShipId], k: usize) {
        for id in ids.iter().copied().chain(self.order.clone()) {
            if self.dead.contains_key(&id) {
                continue;
            }
            // У причала корабль не участвует в движении и стрельбе. Только для гибели
            // переносим его в рабочие копии, не добавляя в порядок участников боя.
            let Some(ship) = self.work.get(&id).or_else(|| self.w.ships.get(&id)) else {
                continue;
            };
            // Помеченный NPC гибнет и в гипере: он уже в списке звезды назначения и из гипера не выйдет. Игрока в гипере отсекает [`Self::off_map`].
            if ship.star != self.star || !crate::dom_program::doomed(ship) {
                continue;
            }
            // Разбитого скриптом уберёт конец суток ([`Self::broken_deaths`]): событие 61 у него уже было. Игрок гибнет
            // в очереди только в сутки, начатые с экрана системы; до них признак остаётся.
            if broken(ship) || self.off_map(id) {
                continue;
            }
            self.work
                .entry(id)
                .or_insert_with(|| self.w.ships[&id].clone());
            // Событие 61 без объектов до `прочность := 0`.
            self.event(id, Fire::bare(ON_DEATH, 0));
            let Some(s) = self.work.get_mut(&id) else {
                continue;
            };
            if let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
                h.hp = 0;
            }
            self.out.struck.push((id, 0));
            self.bury(id, k);
            self.clear_refs(id);
        }
    }

    /// Корабль `t` погиб на шаге `k`; погибшему раньше остаётся его шаг.
    pub(crate) fn bury(&mut self, t: ShipId, k: usize) {
        if self.dead.contains_key(&t) {
            return;
        }
        self.dead.insert(t, k);
        self.out.dead.push((t, k));
        if !self.out.fell.contains(&t) {
            self.out.fell.push(t);
        }
    }

    /// Погибший за эти сутки снова жив: урон скрипта с меткой `NonLethal` вернул ему прочность 1.
    /// Дальше по пути он не идёт — с шага гибели ([`Self::with_world`]).
    pub(crate) fn rise(&mut self, t: ShipId) {
        if self.dead.remove(&t).is_some() {
            self.out.dead.retain(|d| d.0 != t);
            self.out.quiet.remove(&t);
        }
    }

    /// Игрок, сутки которого начались не на экране системы: на планете, у станции, в гипере (и сутки взлёта и прилёта).
    /// Взлёт после планетарного боя с Терроном — уже с него.
    pub(crate) fn off_map(&self, id: ShipId) -> bool {
        let terron = self.w.ai.bosses[2];
        let from_terron = |s: &Ship| {
            terron != 0 && s.docked == Some(terron) && s.order.kind == OrderKind::TakeOff
        };
        (self.w.ships.get(&id))
            .is_some_and(|s| self.w.is_player_ship(s) && !in_space(s) && !from_terron(s))
    }

    /// Конец суток звезды: гибнет каждый корабль её списка с прочностью ≤ 0, а не только убитые этим боем —
    /// разбитого кодом скрипта (`HullHP`, урон вне суток звезды) ремонт за его собственные сутки не поднял.
    /// Событие 61, выпадение и награды у него уже были.
    pub(crate) fn broken_deaths(&mut self, ids: &[ShipId], k: usize) {
        for id in ids.iter().copied().chain(self.order.clone()) {
            if self.dead.contains_key(&id)
                || self.w.lies_dead(id)
                || !(self.now(id)).is_some_and(|s| s.star == self.star && broken(s))
            {
                continue;
            }
            self.bury(id, k);
            self.clear_refs(id);
        }
    }

    /// Таран «Клига»: живой «Клиг» с «камикадзе» взрывается на первом шаге, где до корабля его
    /// приказа не больше 100. «Камикадзе» считается заново: враг жив и в космосе; форсаж либо близость и малый шанс.
    fn rams(&mut self, kligs: &[ShipId], k: usize) {
        for &id in kligs {
            let Some(s) = self.work.get(&id) else {
                continue;
            };
            let far = |t: ShipId| {
                let (a, b) = (self.at(id, k)?, self.at(t, k)?);
                (self.hp(t) > 0).then(|| (a.0 - b.0).hypot(a.1 - b.1))
            };
            let cfg = &self.w.rules.balance.invader;
            if self.hp(id) <= 0 || far(s.order.obj).is_none_or(|d| d > cfg.ram_reach) {
                continue;
            }
            let (Some(d), Some(e)) = (far(s.ai.enemy), self.work.get(&s.ai.enemy)) else {
                continue;
            };
            if s.afterburner
                || d <= cfg.kamikaze_reach * s.speed
                    && crate::ai::power::chance(&self.view(), s, e) <= cfg.kamikaze_chance
            {
                self.ram(id, k);
            }
        }
    }

    /// Взрыв тарана: сам «Клиг» гибнет без урона и защиты, затем каждый корабль звезды в 150, кроме доминаторов той же
    /// серии, теряет `⌊вес корпуса / 3⌋` — без защиты, брони и тяг. Наград никому нет: стрелка нет; выпадения нет ни у
    /// самого «Клига», ни у убитых.
    fn ram(&mut self, id: ShipId, k: usize) {
        let Some(at) = self.at(id, k) else {
            return;
        };
        let series = |s: &Ship| s.look.dominator.map(|d| d.1);
        let own = self.work.get(&id).and_then(series);
        let hull = self.work.get(&id).and_then(|s| {
            let h = s.gear.equipment.iter().find(|i| i.kind == HULL)?;
            Some(h.size)
        });
        let Some(size) = hull else {
            return;
        };
        let cfg = &self.w.rules.balance.invader;
        let (blast, near) = (size / cfg.ram_share, cfg.ram_radius);
        self.set_hp(id, 0);
        self.clear_refs(id);
        self.event(id, Fire::new(ON_DEATH, sref(id), sref(id), 0));
        self.out.events.push((k, EventKind::Rammed { ship: id }));
        self.perish(id, k);
        for t in self.order.clone() {
            let hit = t != id
                && self.hp(t) > 0
                && self
                    .at(t, k)
                    .is_some_and(|p| (p.0 - at.0).hypot(p.1 - at.1) <= near)
                && !self.w.god(t)
                && self
                    .work
                    .get(&t)
                    .is_some_and(|s| own.is_none() || series(s) != own);
            if !hit {
                continue;
            }
            let dmg = self.event(
                id,
                Fire::new(ON_DEALING_KAMIKAZE_DAMAGE, sref(t), none(), blast),
            );
            let dmg = self.event(t, Fire::new(ON_TAKING_DAMAGE, sref(id), none(), dmg));
            let was = self.hp(t);
            let boss = self.w.ai.bosses.contains(&t)
                && (crate::ai::keller::keller_id(self.w) == Some(t) || !self.player_out());
            let left = (was - dmg).max(i32::from(boss)).min(was);
            // Событие гибели — до снижения прочности.
            if left == 0 {
                self.event(t, Fire::new(ON_DEATH, none(), sref(id), 0));
                if let Some(s) = self.work.get_mut(&t) {
                    s.ai.death_cause = crate::aidata::DEATH_EXPLOSION;
                }
            }
            self.set_hp(t, left);
            self.blast_mark(t, was - left, left == 0, k);
            if left == 0 {
                self.perish(t, k);
            }
        }
    }

    fn set_hp(&mut self, id: ShipId, hp: i32) {
        if let Some(h) = self
            .work
            .get_mut(&id)
            .and_then(|s| s.gear.equipment.iter_mut().find(|i| i.kind == HULL))
        {
            h.hp = hp;
            self.out.struck.push((id, hp));
        }
    }

    /// Красное число урона корабля `ship` от взрыва предмета или тарана.
    pub(crate) fn blast_mark(&mut self, ship: ShipId, damage: i32, killed: bool, k: usize) {
        self.out.events.push((
            k,
            EventKind::BlastDamage {
                ship,
                damage,
                killed,
            },
        ));
    }

    /// Урон шока: кораблям в обычном космосе, не погибшим, с `Round(шок) ≥ 1` — попадание без стрелка
    /// уроном `Round(сила)`, класс «энергия», хрупкость корпуса и усиление цели, не убивает (корпус не ниже 1); износ —
    /// как у попадания; в плёнку — эффект `Shock` на самом корабле. Сила не
    /// тратится. Окна, защиты и брони нет; босс вне видимости игрока —
    /// вдвое. Защитные энергоартефакты — `U` корабля (п. 3), урон 0 после них — `U`: 1 или 2 (п. 5).
    /// Импульсные щиты — поглощение, как у попадания. Келлер у ауры Бертора — `× 0,8` (п. 6).
    pub(crate) fn shock_step(&mut self, k: usize) {
        for id in self.order.clone() {
            // Игрок в режиме бога и NPC в стазисе шока не получают.
            if self.dead.contains_key(&id) || self.w.god(id) || self.stands_still(id) {
                continue;
            }
            let Some(s) = self.work.get(&id) else {
                continue;
            };
            let p = crate::effects::effect_round(s, crate::effects::SHOCK);
            if p < 1 || self.at(id, k).is_none() || Self::hull_hp(s) < 1 {
                continue;
            }
            let mut rng = ShipRng(s.ai.rng);
            let mut v = target_artifacts(self.w, s, 0, f64::from(p), &mut rng);
            if v < 1.0 {
                v = if rng.unit() < self.w.rules.balance.combat.low_damage {
                    1.0
                } else {
                    self.w.rules.balance.hits.small
                };
            }
            if self.near_aura(s, k) == Some(1) {
                self.out.aura(s.id, 1, k);
                v = r24(v * self.w.rules.balance.combat.keller_aura);
            }
            v = r24(v * hull_fragility(self.w, s, 0));
            let boost = f64::from(crate::effects::effect(s, crate::effects::BOOST));
            if boost > 0.01 {
                v = r24(v / r24(1.0 + r24(boost / 100.0)));
            }
            if self.w.ai.bosses.contains(&id)
                && !self.player_out()
                && s.ai.no_player_days > self.w.rules.balance.combat.boss_days
            {
                v *= self.w.rules.balance.combat.boss_defense;
            }
            // Телепортирующийся в другую звезду — 0 (п. 10 урона шока); импульсные щиты — поглощение.
            let dmg = if teleporting_away(s)
                || (crate::flagship::shields_on(s) && absorbed(defense_k_of(self.w, s), &mut rng))
            {
                0
            } else {
                rd(v)
            };
            if dmg <= 0 {
                if let Some(s) = self.work.get_mut(&id) {
                    s.ai.rng = rng.0;
                }
                continue;
            }
            let marks = Marks {
                bits: mark::ENERGY | mark::NON_LETHAL,
                ..Marks::default()
            };
            let (damage, _) = self.take(0, id, dmg, marks, k, &mut rng);
            self.out.shots.push(Hit {
                step: k,
                from: id,
                to: id,
                to_kind: mv_film::TO_SHIP,
                effect: ShotEffect::Shock,
                palette: 0,
                damage,
                killed: false,
                sound: false,
            });
        }
    }

    fn swarm_strikes(&mut self, k: usize) {
        for id in self.order.clone() {
            if self.dead.contains_key(&id) || self.w.god(id) || self.stands_still(id) {
                continue;
            }
            let Some(b) = self.work.get(&id).cloned() else {
                continue;
            };
            if b.ai.swarm.0 <= 0 || self.at(id, k).is_none() {
                continue;
            }
            let sid = b.ai.swarm.1;
            if !self.out.swarm.contains(&(id, sid)) {
                self.out.swarm.push((id, sid));
            }
            let a = self
                .work
                .get(&sid)
                .or_else(|| self.w.ships.get(&sid))
                .cloned();
            self.flag_fight(sid, id);
            if let (Some(from), Some(to)) =
                (self.firing_position(sid, k), self.firing_position(id, k))
            {
                self.camera_event(k, sid, from, to);
                self.camera_event(k, id, to, from);
            }
            let base = crate::flagship::strike_damage(self.w, a.as_ref(), &b);
            if let Some(a) = &a {
                self.react(a, &b);
                self.script_marks(a, &b, true);
            }
            let mut rng = ShipRng(self.work.get(&id).map_or(b.ai.rng, |s| s.ai.rng));
            let w = &*self.w;
            let mut v = target_artifacts(w, &b, 0, f64::from(base), &mut rng);
            if a.as_ref().is_some_and(shaky) {
                v = r24(v * rng.unit());
            }
            if v < 1.0 {
                v = if rng.unit() < self.w.rules.balance.combat.low_damage {
                    1.0
                } else {
                    self.w.rules.balance.hits.small
                };
            }
            if self.near_aura(&b, k) == Some(1) {
                self.out.aura(b.id, 1, k);
                v = r24(v * w.rules.balance.combat.keller_aura);
            }
            v = r24(v * hull_fragility(w, &b, 0));
            let boost = |s: &Ship| f64::from(crate::effects::effect(s, crate::effects::BOOST));
            if boost(&b) > 0.01 {
                v = r24(v / r24(1.0 + r24(boost(&b) / 100.0)));
            }
            if let Some(a) = &a
                && boost(a) > 0.01
            {
                v = r24(v * r24(1.0 + r24(boost(a) / 100.0)));
            }
            if w.ai.bosses.contains(&id)
                && !self.player_out()
                && b.ai.no_player_days > w.rules.balance.combat.boss_days
            {
                v *= self.w.rules.balance.combat.boss_defense;
            }
            let dmg = if teleporting_away(&b)
                || (crate::flagship::shields_on(&b) && absorbed(defense_k_of(w, &b), &mut rng))
            {
                0
            } else {
                rd(v)
            };
            if dmg <= 0 {
                if let Some(s) = self.work.get_mut(&id) {
                    s.ai.rng = rng.0;
                }
                continue;
            }
            let marks = Marks {
                bits: mark::ENERGY,
                ..Marks::default()
            };
            let from = a.as_ref().map_or(0, |a| a.id);
            let (damage, killed) = self.take(from, id, dmg, marks, k, &mut rng);
            if killed && let Some(b) = self.work.get_mut(&id) {
                b.ai.death_cause = crate::aidata::DEATH_INTERCEPTOR;
            }
            self.out.shots.push(Hit {
                step: k,
                from: if from != 0 { from } else { id },
                to: id,
                to_kind: mv_film::TO_SHIP,
                effect: ShotEffect::NoGraph,
                palette: 0,
                damage,
                killed,
                sound: false,
            });
        }
    }

    /// Расход энергии перехватчиков на шаге `4 · (S div 5)`: у цели в обычном космосе, не погибшей, с источником —
    /// у источника энергия ≥ 3: −3 и заходов −1; иначе энергия источника 0 и заходов 0. Заходов 0 — источник снимается:
    /// снятые жаром перехватчики ([`Self::heat`]) эти 3 ещё стоят. Источника нет — заход не вычитается, кроме
    /// перехватчиков погибшего игрока партии: их заходы оплачены при выпуске.
    fn swarm_energy(&mut self, k: usize) {
        for id in self.order.clone() {
            if self.dead.contains_key(&id) || self.stands_still(id) {
                continue;
            }
            let Some(b) = self.work.get(&id) else {
                continue;
            };
            let sid = b.ai.swarm.1;
            let bereft = b.ai.swarm_paid;
            if (sid == 0 && !bereft) || self.at(id, k).is_none() {
                continue;
            }
            let paid = bereft || {
                // Источник вне этой звезды — запись мира (в бою звезды его копии нет).
                let src = if self.work.contains_key(&sid) {
                    self.work.get_mut(&sid)
                } else {
                    self.w.ships.get_mut(&sid)
                };
                match src.and_then(crate::flagship::capital_mut) {
                    Some(c) if c.energy >= self.w.rules.balance.swarm.pass => {
                        c.energy -= self.w.rules.balance.swarm.pass;
                        true
                    }
                    Some(c) => {
                        c.energy = 0;
                        false
                    }
                    None => false,
                }
            };
            let Some(b) = self.work.get_mut(&id) else {
                continue;
            };
            b.ai.swarm.0 = if paid { b.ai.swarm.0 - 1 } else { 0 };
            if b.ai.swarm.0 <= 0 {
                crate::flagship::set_swarm(b, 0, 0);
            }
        }
    }

    /// Высасывание (метка Drain): стрелок восстанавливает прочность на урон попадания; в плёнку — число `+N` на
    /// самом стрелке.
    fn drain(&mut self, shooter: ShipId, dmg: i32, k: usize) {
        let by_player = self.work.get(&shooter).is_some_and(crate::death::human);
        let Some(h) = self
            .work
            .get_mut(&shooter)
            .and_then(|a| a.gear.equipment.iter_mut().find(|i| i.kind == HULL))
        else {
            return;
        };
        let before = h.hp;
        h.hp = (h.hp + dmg).min(h.size);
        // Высосанный корпус игрока: `min(недостача корпуса, урон)`.
        if by_player && h.hp > before {
            let n = (h.hp - before) as u32;
            self.out
                .ach_stats
                .push((shooter, crate::achievements::Stat::Drain, n));
        }
        self.out.shots.push(Hit {
            step: k,
            from: shooter,
            to: shooter,
            to_kind: mv_film::TO_SHIP,
            effect: ShotEffect::NoGraph,
            palette: self.vis.palette,
            damage: before - h.hp,
            killed: false,
            sound: false,
        });
    }

    /// Реакция цели на прямое попадание: «враг» := стрелок (транклюкатор своего хозяина врагом не
    /// ставит). Цель-рейнджер — к стрелку-рейнджеру, к напарнику-рейнджеру любого стрелка и к хозяину-рейнджеру
    /// транклюкатора, каждому `Round(линейно(прочность; 0,5·наибольшая → −80, наибольшая → −20))`. Пират — к
    /// стрелку-рейнджеру (за дрона — к его хозяину) −10, к напарнику −5 и ещё правит главную пиратскую планету. Торговец — к стрелку-рейнджеру −10, к его напарнику −5; родная планета военного (коалиции) — к
    /// обоим −3; хозяину дрона — ничего. Станция — [`Fight::station_react`]. Доминатор берёт «врагом» стрелка
    /// с владельцем не 5, а с владельцем 5 — только другой серии; отношений доминаторы не меняют.
    pub(crate) fn react(&mut self, a: &Ship, b: &Ship) {
        let penalties = &self.w.rules.balance.hits;
        let w = &*self.w;
        let index = |s: &Ship| {
            w.ai.ranger_ids
                .iter()
                .position(|r| *r == s.id)
                .filter(|_| s.look.label == LABEL_RANGER || s.human || s.player.is_some())
        };
        let master = a.ai.drone.as_ref().and_then(|d| w.ships.get(&d.master));
        let main = index(a)
            .map(|i| (i, a))
            .or_else(|| master.and_then(|m| index(m).map(|i| (i, m))));
        let partner = main
            .map(|(_, r)| r.ai.partner)
            .filter(|&p| p != 0)
            .and_then(|p| w.ships.get(&p))
            .and_then(index);
        let Some(t) = self.work.get_mut(&b.id) else {
            return;
        };
        let kin = dominator(b) && a.owner == OWNER_DOMINATORS && series_of(a) == series_of(b);
        if !kin && b.ai.drone.as_ref().is_none_or(|d| d.master != a.id) {
            t.ai.enemy = a.id;
        }
        if b.is_station() {
            let m = master.and_then(|m| index(m).map(|i| (i, m.clone())));
            self.station_react(a, b, m.as_ref().map(|(i, s)| (*i, s)));
            return;
        }
        if dominator(b) {
            return;
        }
        if b.look.label == LABEL_PIRATE {
            let Some((i, r)) = main else {
                return;
            };
            // Пират: к рейнджеру −10, к его напарнику −5; при положении пирата 7–8 и положении рейнджера
            // 2–3 главная пиратская планета клана ещё снижает к нему отношение на 3 / 1 (не ниже 0).
            let main_pirate = w
                .planets
                .values()
                .find(|p| p.ai.main_pirate && p.owner == crate::ai::view::OWNER_PIRATES)
                .map(|p| p.id);
            let pirate_side = matches!(b.ai.standing, 7 | 8);
            let partner_ship = r.ai.partner;
            let steps =
                std::iter::once((i, r.ai.standing, -penalties.direct, -penalties.pirate_world))
                    .chain(partner.map(|p| {
                        let st = w.ships.get(&partner_ship).map_or(0, |x| x.ai.standing);
                        (p, st, -penalties.indirect, -penalties.pirate_mate)
                    }));
            for (k, standing, d, dp) in steps {
                if let Some(rel) = t.ai.relations.get_mut(k) {
                    *rel = (i32::from(*rel) + d).clamp(0, 100) as u8;
                }
                if let Some(mp) = main_pirate.filter(|_| pirate_side && matches!(standing, 2 | 3)) {
                    self.out.planet_rel.push((mp, k, dp));
                }
            }
            return;
        }
        // Напарник-рейнджер — самого стрелка; у транклюкатора его нет.
        let own = index(a);
        let mate = w
            .ships
            .get(&a.ai.partner)
            .filter(|_| a.ai.partner != 0)
            .and_then(index);
        let steps: Vec<(usize, i32)> = match b.look.label {
            _ if crate::death::is_ranger(b) => {
                let (size, hp) = b
                    .gear
                    .equipment
                    .iter()
                    .find(|x| x.kind == HULL)
                    .map_or((1, 1), |h| (h.size.max(1), h.hp));
                let s = f64::from(size);
                let delta = rd(lerp_clamped(
                    f64::from(hp),
                    penalties.ranger_hull * s,
                    -penalties.critical,
                    s,
                    -penalties.intact,
                ));
                let master = master.and_then(index);
                (own.into_iter().chain(mate).chain(master))
                    .map(|k| (k, delta))
                    .collect()
            }
            LABEL_MILITARY => {
                // Родная планета — только коалиции: к стрелку-рейнджеру и к его напарнику.
                let home = b.ai.home;
                if own.is_some() && w.planets.get(&home).is_some_and(|p| p.owner <= 4) {
                    for k in own.into_iter().chain(mate) {
                        self.out.planet_rel.push((home, k, -penalties.home));
                    }
                }
                return;
            }
            _ => own.map_or_else(Vec::new, |k| {
                std::iter::once((k, -penalties.civil))
                    .chain(mate.map(|m| (m, -penalties.partner)))
                    .collect()
            }),
        };
        for (k, d) in steps {
            if let Some(r) = t.ai.relations.get_mut(k) {
                *r = (i32::from(*r) + d).clamp(0, 100) as u8;
            }
        }
    }

    /// Прочность корпуса корабля рабочей копии (нет корпуса — 0).
    fn hull_hp(s: &Ship) -> i32 {
        s.gear
            .equipment
            .iter()
            .find(|i| i.kind == HULL)
            .map_or(0, |h| h.hp)
    }

    /// Живой «Бертор» (подвид 6) серии `series` в обычном пространстве на шаге `k`, не дальше 500 от точки `p`,
    /// кроме `not`.
    fn bertor_near(&self, series: u8, p: (f64, f64), k: usize, not: ShipId) -> bool {
        let penalties = &self.w.rules.balance.hits;
        self.order
            .iter()
            .filter_map(|id| self.work.get(id))
            .any(|b| {
                b.id != not
                    && b.look.dominator == Some((6, series))
                    && Self::hull_hp(b) > 0
                    && self.at(b.id, k).is_some_and(|q| {
                        (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)
                            <= penalties.radius * penalties.radius
                    })
            })
    }

    /// «Рядом с аурой»: доминатор не босс (подвид 0) и не «Бертор» (6), без своей фракции скрипта, и
    /// в звезде есть другой живой «Бертор» той же серии в обычном пространстве не дальше 500. Итог — серия или `None`.
    pub(crate) fn near_aura(&self, s: &Ship, k: usize) -> Option<u8> {
        let (kind, series) = s.look.dominator?;
        if kind == 0 || kind == 6 || self.w.own_script_faction(s.id) {
            return None;
        }
        self.bertor_near(series, self.last_pos(s.id, k), k, s.id)
            .then_some(series)
    }

    fn radial_step(&mut self, k: usize) {
        for &ship in &self.order {
            let Some(s) = self.work.get(&ship) else {
                continue;
            };
            let Some((6, palette)) = s.look.dominator else {
                continue;
            };
            let Some((x, y)) = self.at(ship, k).filter(|_| Self::hull_hp(s) > 0) else {
                continue;
            };
            self.out.events.push((
                k,
                EventKind::RadialEffect {
                    ship,
                    palette,
                    at: (x as f32, y as f32),
                },
            ));
        }
    }

    /// Шаг аур на `k div ⌊шагов/9⌋ = 3`: по кораблям звезды по порядку — Террон рядом с аурой чинится на
    /// `max(1, Round(вес · 0,05))`; сам «Бертор» изнашивает каждому живому кораблю звезды в обычном пространстве не
    /// дальше 500 (кроме доминаторов подвида 0 и 6) надетые целые доминаторские предметы вида 43…68 и 73 другой серии,
    /// без своей фракции, на `I[5, 10]` генератора «Бертора» с событием и сообщением о поломке от силы.
    fn aura_step(&mut self, k: usize) {
        let order = self.order.clone();
        for id in order {
            let Some(s) = self.work.get(&id) else {
                continue;
            };
            let Some(p) = self.at(id, k).filter(|_| Self::hull_hp(s) > 0) else {
                continue;
            };
            let Some((kind, series)) = s.look.dominator else {
                continue;
            };
            if series == 2 && self.near_aura(s, k).is_some() {
                self.out.events.push((
                    k,
                    EventKind::AuraEffect {
                        ship: id,
                        palette: 2,
                    },
                ));
                let s = self.work.get_mut(&id).expect("есть");
                if let Some(h) = s.gear.equipment.iter_mut().find(|i| i.kind == HULL) {
                    let add = rd(f64::from(h.size) * self.w.rules.balance.hits.heal).max(1);
                    h.hp = (h.hp + add).min(h.size);
                    // Число «+N» цветом доминаторов — полная величина, и у целого корпуса.
                    self.out.shots.push(Hit {
                        step: k,
                        from: id,
                        to: id,
                        to_kind: mv_film::TO_SHIP,
                        effect: ShotEffect::NoGraph,
                        palette: 0,
                        damage: -add,
                        killed: false,
                        sound: false,
                    });
                }
                continue;
            }
            if kind != 6 {
                continue;
            }
            let victims: Vec<ShipId> = self
                .order
                .iter()
                .filter_map(|x| self.work.get(x))
                .filter(|t| {
                    t.id != id
                        && Self::hull_hp(t) > 0
                        && !matches!(t.look.dominator, Some((0 | 6, _)))
                        && self.at(t.id, k).is_some_and(|q| {
                            (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2)
                                <= self.w.rules.balance.hits.radius
                                    * self.w.rules.balance.hits.radius
                        })
                })
                .map(|t| t.id)
                .collect();
            let mut rng = ShipRng(self.work[&id].ai.rng);
            for v in victims {
                let picks: Vec<_> = self.work.get(&v).map_or(Vec::new(), |t| {
                    (0..t.gear.equipment.len())
                        .filter(|&i| {
                            let it = &t.gear.equipment[i];
                            it.owner == 5
                                && it.dom_series != series
                                && (matches!(it.kind, 43..=68 | 73))
                                && it.installed
                                && !it.broken
                                && it.faction.is_empty()
                        })
                        .map(|i| (i, t.gear.equipment[i].id))
                        .collect()
                });
                for (slot, item) in picks {
                    let Some(s) = self.work.get(&v) else { break };
                    let Some(i) = gear_slot(s, slot, item) else {
                        continue;
                    };
                    if s.gear.equipment[i].broken {
                        continue;
                    }
                    let x = f64::from(rng.int(
                        self.w.rules.balance.hits.aura_min,
                        self.w.rules.balance.hits.aura_max,
                    ));
                    self.wear_item(v, false, i, x, ON_REDUCE_EQ_FORCE);
                    self.break_message(v, item, "BrokenByForce");
                }
            }
            if let Some(s) = self.work.get_mut(&id) {
                s.ai.rng = rng.0;
            }
        }
    }

    /// Пузырь поломки после износа «сила» или «использование».
    fn break_message(&mut self, id: ShipId, item: u32, event: &str) {
        let Some(s) = self.work.get(&id).filter(|s| self.w.is_player_ship(s)) else {
            return;
        };
        let Some(it) = s
            .gear
            .equipment
            .iter()
            .find(|it| it.id == item && it.broken && it.installed)
        else {
            return;
        };
        let block = match it.kind {
            43..=49 => crate::ai::shop::GEAR_BLOCKS[usize::from(it.kind - 43)],
            WEAPON_FIRST..=WEAPON_LAST => "Weapon",
            _ => return,
        };
        if let Some(text) = self.w.lines_opt(&format!("Items.{block}.{event}")) {
            let text = text.replace("<Name>", &crate::talk::yellow(&self.w.item_name(it)));
            self.out.broken.push((id, text));
        }
    }

    /// Реакция станции на прямое попадание. «Враг» уже стоит.
    /// Положение 9 — больше ничего. «Независимая» — положение вне маски стороны звезды или звезда своей фракции. По
    /// очереди: стрелок-рейнджер `−10`, его напарник-рейнджер `−5`, хозяин-рейнджер транклюкатора-стрелка `−10` —
    /// отношение станции; независимая на этом кончает реакцию; иначе одно из двух: сторона звезды — пираты и главная
    /// пиратская планета есть — то же отношение только ей, иначе — каждой обитаемой планете звезды (сторона — не
    /// доминаторы). В конце у не независимой станции
    /// стрелку — рейнджеру, пирату, транспорту или военному — счётчик «побед в текущей системе» стороны звезды, если 0,
    /// := 1.
    fn station_react(&mut self, a: &Ship, b: &Ship, master: Option<(usize, &Ship)>) {
        let penalties = &self.w.rules.balance.hits;
        if b.ai.standing == 9 {
            return;
        }
        let w = &*self.w;
        let star = w.stars.get(&b.star);
        let control = star.map_or(crate::ai::view::SIDE_COALITION, |s| s.ai.control[0]);
        let independent = !crate::ai::ranger::standing_in_side_mask(b.ai.standing, control)
            || star.is_some_and(|s| s.ai.faction);
        let index = |s: &Ship| {
            w.ai.ranger_ids
                .iter()
                .position(|r| *r == s.id)
                .filter(|_| s.look.label == LABEL_RANGER || s.human || s.player.is_some())
        };
        let mut steps: Vec<(usize, i32)> = Vec::new();
        if let Some(i) = index(a) {
            steps.push((i, -penalties.station));
        }
        if let Some(p) = w.ships.get(&a.ai.partner).filter(|_| a.ai.partner != 0)
            && let Some(pi) = index(p)
        {
            steps.push((pi, -penalties.station_mate));
        }
        if let Some((mi, _)) = master {
            steps.push((mi, -penalties.station));
        }
        let main_pirate = w
            .planets
            .values()
            .find(|p| p.ai.main_pirate)
            .map(|p| p.id)
            .filter(|_| control == crate::ai::view::SIDE_PIRATES);
        let planets: Vec<PlanetId> = if let Some(id) = main_pirate {
            vec![id]
        } else if control == crate::ai::view::SIDE_DOMINATORS {
            Vec::new()
        } else {
            w.planets
                .values()
                .filter(|p| p.star == b.star && p.owner != crate::econ::OWNER_EMPTY)
                .map(|p| p.id)
                .collect()
        };
        for (k, d) in steps {
            if let Some(t) = self.work.get_mut(&b.id)
                && let Some(r) = t.ai.relations.get_mut(k)
            {
                *r = (i32::from(*r) + d).clamp(0, 100) as u8;
            }
            if independent {
                return;
            }
            for pid in &planets {
                self.out.planet_rel.push((*pid, k, d));
            }
        }
        if independent
            || !matches!(
                a.look.label,
                LABEL_RANGER | LABEL_PIRATE | LABEL_MILITARY | crate::ai::view::LABEL_TRANSPORT
            ) && !(a.human || a.player.is_some())
        {
            return;
        }
        // Счётчик стороны звезды: коалиция — «обычные», доминаторы — доминаторы, пираты — пираты.
        let idx = match control {
            crate::ai::view::SIDE_DOMINATORS => 0,
            crate::ai::view::SIDE_PIRATES => 1,
            _ => 2,
        };
        if let Some(s) = self.work.get_mut(&a.id)
            && s.ai.system_wins[idx] == 0
        {
            s.ai.system_wins[idx] = 1;
        }
    }
}

/// Корабль телепортируется в другую звезду: урон по нему — 0.
pub(crate) fn teleporting_away(s: &Ship) -> bool {
    s.order.kind == OrderKind::Teleport && s.order.obj != s.star
}
