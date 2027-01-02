use crate::ai::buy::{self, Shot};
use crate::cfgtree::CfgTree;
use crate::model::{GearItem, ModRef, World};
use crate::shopdata::ShopTables;
use mv_film::ShotEffect;
use serde::{Deserialize, Serialize};

/// Вид предмета «орудие мода».
pub const KIND: u8 = 68;

/// Метки урона — биты 0…20.
pub const FLAG_NAMES: [&str; 21] = [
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

/// Виды выстрела: `Normal` и по порядку проверки подстроки (`SetCustomWeaponShotData`).
pub const SHOT_NAMES: [&str; 8] = [
    "Normal",
    "Splash",
    "Exploder",
    "AreaDamage",
    "Torpedo",
    "Missile",
    "Rocket",
    "Chain",
];

/// Доступность: номер — место в списке; иное — `Free`.
pub const AVAILABILITY: [&str; 11] = [
    "Free",
    "CoalitionOnly",
    "PirateOnly",
    "NotSold",
    "NotSoldAndNodeRepair",
    "MalocOnly",
    "PelengOnly",
    "PeopleOnly",
    "FeiOnly",
    "GaalOnly",
    "SystemOnly",
];

/// Описание своего орудия.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomWeapon {
    pub name: String,
    pub kind: u8,
    pub hash: u32,
    pub tech: u8,
    /// Номер изобретения.
    pub invention: u8,
    pub k_cost: f64,
    pub dmg_min: i32,
    pub dmg_max: i32,
    pub avg_size: i32,
    pub avg_range: i32,
    /// Скорость выстрела, %.
    pub shot_speed: i32,
    pub missile_range: i32,
    pub missile_vmax: i32,
    pub missile_vmin: i32,
    pub missile_hit: u8,
    /// Метки урона, биты [`FLAG_NAMES`].
    pub flags: u32,
    /// Вид выстрела — имя из [`SHOT_NAMES`].
    pub shot: String,
    pub shots: u8,
    pub attacks: u8,
    pub radius2: f64,
    pub drop: f64,
    pub levels: [f64; 8],
    pub graphics: [String; 3],
    pub palette: i32,
    /// Доступность — номер в [`AVAILABILITY`].
    pub availability: u8,
    /// Вид для аркады (историческое имя поля слепка).
    pub planet_kind: u8,
}

/// DamageSet обычного орудия из Lang.dat: поиск по подстрокам,
/// три метки задаются только из скрипта.
pub(crate) fn stock_flags(s: &str) -> u32 {
    let mut flags = 0;
    for (i, name) in FLAG_NAMES.into_iter().enumerate() {
        if !matches!(name, "DecelerateA" | "DecelerateAEx" | "NonLethal") && s.contains(name) {
            flags |= 1 << i;
        }
    }
    flags
}

/// Метки урона по строке имён через запятую; число — как есть.
pub fn parse_flags(s: &str) -> u32 {
    if let Ok(n) = s.trim().parse::<i64>() {
        return n as u32;
    }
    s.split([',', ' ', ';'])
        .map(str::trim)
        .filter_map(|t| FLAG_NAMES.iter().position(|n| n.eq_ignore_ascii_case(t)))
        .fold(0, |m, b| m | (1 << b))
}

/// Вид выстрела по подстроке и число выстрелов: `Normal` есть — обычный; иначе первая из [`SHOT_NAMES`] после него;
/// нет — обычный. Выстрелов 1, у `Chain` / `Missile` / `Rocket` — цифры строки.
pub fn parse_shot(s: &str) -> (String, u8) {
    let kind = if s.contains("Normal") {
        "Normal"
    } else {
        SHOT_NAMES[1..]
            .iter()
            .find(|n| s.contains(*n))
            .copied()
            .unwrap_or("Normal")
    };
    let n = if matches!(kind, "Chain" | "Missile" | "Rocket") {
        let d: String = s.chars().filter(char::is_ascii_digit).collect();
        d.parse::<u8>().unwrap_or(1).max(1)
    } else {
        1
    };
    (kind.to_string(), n)
}

/// Хэш имени: CRC-32 по UTF-16 имени; он же — зерно шума оценки орудия у ИИ (у обычного —
/// `171 · вид`).
pub fn name_hash(name: &str) -> u32 {
    crate::scripts::api_more6::module_block_hash(name)
}

fn by_name(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

pub fn sort(list: &mut [CustomWeapon]) {
    list.sort_by(|a, b| by_name(&a.name, &b.name));
}

/// Новое описание — на своё место по имени; прежнее с тем же именем заменяется.
pub fn put(list: &mut Vec<CustomWeapon>, cw: CustomWeapon) {
    match list.binary_search_by(|c| by_name(&c.name, &cw.name)) {
        Ok(i) => list[i] = cw,
        Err(i) => list.insert(i, cw),
    }
}

/// Набор доступностей для выбора вида орудия: биты номеров [`AVAILABILITY`].
pub type Access = u16;
/// «Свободные».
pub const FREE: Access = 1;
/// «Только коалиция».
pub const COALITION: Access = 1 << 1;
/// «Пиратские».
pub const PIRATE: Access = 1 << 2;
/// «Не продаётся».
pub const NOT_SOLD: Access = 1 << 3;
/// «Не продаётся, ремонт за узлы».
pub const NODES: Access = 1 << 4;
/// Расовые, любой расы.
pub const RACES: Access = 0b1_1111 << 5;

/// Доступность «только своя раса» владельца `owner` (0…4); у прочих — пусто.
pub fn race_access(owner: i32) -> Access {
    if (0..=4).contains(&owner) {
        1 << (5 + owner)
    } else {
        0
    }
}

/// Доступность обычного орудия 1…18 — номер в [`AVAILABILITY`].
pub fn stock_availability(k: u8) -> u8 {
    match k {
        13..=15 => 4,
        16..=18 => 2,
        _ => 0,
    }
}

/// Модули орудия, чьи метки действуют в выстреле: особый, обычный и дополнительные.
pub(crate) fn gun_modules(it: &GearItem) -> impl Iterator<Item = &ModRef> {
    let extra = it.extra.iter().filter(|(_, n)| *n > 0).map(|(m, _)| m);
    it.special.iter().chain(&it.mm).chain(extra)
}

/// Номер первого своего орудия там, где выбирают вид орудия (`Offer::weapon`): 1…18 — обычные, `FIRST + i` — запись
/// `i` таблицы галактики. 19 не занят: столько даёт «вид − 49» у предмета вида 68.
pub const FIRST: u8 = 20;

/// Орудия на выбор: уровни обычных и таблица своих.
#[derive(Clone, Copy)]
pub(crate) struct Pool<'a> {
    pub levels: &'a [u8; 18],
    pub custom: &'a [CustomWeapon],
}

impl Pool<'_> {
    /// Допущенные набором `access` с уровнями: обычные по номеру, затем свои по имени.
    fn allowed(self, access: Access) -> Vec<(u8, i32)> {
        let open = |a: u8| {
            1u16.checked_shl(u32::from(a))
                .is_some_and(|b| access & b != 0)
        };
        let mut list: Vec<(u8, i32)> = (1..=18u8)
            .filter(|&k| open(stock_availability(k)))
            .map(|k| (k, i32::from(self.levels[usize::from(k - 1)])))
            .collect();
        let mut own: Vec<(u8, &CustomWeapon)> = (FIRST..=u8::MAX)
            .zip(self.custom)
            .filter(|(_, c)| open(c.availability))
            .collect();
        own.sort_by(|a, b| a.1.name.encode_utf16().cmp(b.1.name.encode_utf16()));
        list.extend(own.into_iter().map(|(n, c)| (n, i32::from(c.tech))));
        list
    }

    /// Кандидаты выбора вида: допущенные с уровнем в `[lo, hi]`; нет таких — ближайшее по уровню допущенное
    /// (первое из равных), нет и его — орудие 1. Список не пуст. Берут `К[s mod |К|]`, тяг выбор не делает.
    pub fn candidates(self, access: Access, lo: i32, hi: i32) -> Vec<u8> {
        let list = self.allowed(access);
        let cand: Vec<u8> = list
            .iter()
            .filter(|x| (lo..=hi).contains(&x.1))
            .map(|x| x.0)
            .collect();
        if !cand.is_empty() {
            return cand;
        }
        let near = list.iter().min_by_key(|x| (lo - x.1).max(x.1 - hi));
        vec![near.map_or(1, |x| x.0)]
    }

    /// Выбранный вид `К[s mod |К|]`.
    pub fn pick(self, access: Access, lo: i32, hi: i32, s: u32) -> u8 {
        let cand = self.candidates(access, lo, hi);
        cand[s as usize % cand.len()]
    }
}

/// Описание своего орудия предмета `it` (вид 68, по имени) в таблице `list`; у прочих и без записи — `None`.
pub(crate) fn of<'a>(list: &'a [CustomWeapon], it: &GearItem) -> Option<&'a CustomWeapon> {
    named(list, it.kind, &it.name)
}

/// То же по виду и имени — так помнит своё орудие и ракета в полёте.
fn named<'a>(list: &'a [CustomWeapon], kind: u8, name: &str) -> Option<&'a CustomWeapon> {
    (kind == KIND)
        .then(|| list.iter().find(|c| c.name == name))
        .flatten()
}

/// Орудие «не продаётся, ремонт за узлы»: обычные 13…15 и свои с той же доступностью.
pub(crate) fn node_weapon(list: &[CustomWeapon], it: &GearItem) -> bool {
    match it.kind {
        50..=67 => stock_availability(it.kind - 49) == 4,
        _ => of(list, it).is_some_and(|c| c.availability == 4),
    }
}

impl World {
    pub(crate) fn weapon_pool(&self) -> Pool<'_> {
        Pool {
            levels: &self.rules.balance.economy.weapon_level,
            custom: &self.ai.custom_weapons,
        }
    }

    /// Описание своего орудия предмета.
    pub(crate) fn custom_of(&self, it: &GearItem) -> Option<&CustomWeapon> {
        of(&self.ai.custom_weapons, it)
    }

    /// Описание своего орудия по виду и имени (предмет или ракета в полёте).
    pub(crate) fn custom_named(&self, kind: u8, name: &str) -> Option<&CustomWeapon> {
        named(&self.ai.custom_weapons, kind, name)
    }

    /// Метки сверх вида орудия — именами, как в `WeaponMods`: у своего орудия — метки
    /// описания, у любого — метки модулей `modules`, кроме классов урона: класс модуль не меняет. С ними
    /// [`crate::combat_events::weapon_marks`] даёт все метки попадания.
    pub(crate) fn weapon_mods<'m>(
        &self,
        kind: u8,
        name: &str,
        modules: impl IntoIterator<Item = &'m ModRef>,
    ) -> String {
        let own = self.custom_named(kind, name).map_or(0, |c| c.flags);
        let mut mods = String::new();
        let mut add = |mark: &str| {
            mods.push_str(mark);
            mods.push(',');
        };
        (0..)
            .zip(FLAG_NAMES)
            .filter(|(bit, _)| own >> bit & 1 != 0)
            .for_each(|(_, mark)| add(mark));
        for t in modules.into_iter().filter_map(|m| self.template(m)) {
            t.mods
                .split(|c: char| !c.is_alphanumeric())
                .filter(|mark| !mark.is_empty() && !FLAG_NAMES[..3].contains(mark))
                .for_each(&mut add);
        }
        mods
    }

    /// Метки самого орудия, без модулей: вида или описания.
    pub(crate) fn gun_class_marks(&self, it: &GearItem) -> u32 {
        let mods = self.weapon_mods(it.kind, &it.name, None);
        crate::combat_events::weapon_marks(&self.rules.shop.guns, it.kind, &mods)
    }

    /// Рисунки орудия: выстрел и побочное попадание; «область» — [`World::weapon_area`].
    pub(crate) fn weapon_looks(&self, it: &GearItem) -> [ShotEffect; 2] {
        match self.custom_of(it) {
            Some(c) => [0, 1].map(|i| look(&c.graphics[i])),
            None => [
                ShotEffect::Block(it.kind.saturating_sub(50)),
                match it.kind {
                    58 => ShotEffect::Nine,
                    62 => ShotEffect::Block(12),
                    _ => ShotEffect::NoGraph,
                },
            ],
        }
    }

    /// Вспышка «области» орудия: у `Exploder` — на погибшей цели, у `AreaDamage` — на самом
    /// стрелке. Имени нет — вспышки нет; из обычных орудий она есть только у вида 63, кольцо вокруг стрелка.
    pub(crate) fn weapon_area(&self, it: &GearItem) -> Option<ShotEffect> {
        let Some(c) = self.custom_of(it) else {
            return (it.kind == 63).then_some(ShotEffect::Block(13));
        };
        let name = &c.graphics[2];
        if name.strip_prefix("Weapon.") == Some("MissileHit") {
            return Some(ShotEffect::MissileHit);
        }
        Some(look(name)).filter(|e| *e != ShotEffect::NoGraph)
    }

    /// Палитра выстрела: `ShotVisual` особого модуля, иначе палитра описания своего орудия, иначе 0; `ShotVisual` −1 — то же, что нет.
    pub(crate) fn weapon_palette(&self, kind: u8, name: &str, special: Option<&ModRef>) -> u16 {
        let shot = special
            .and_then(|m| self.template(m))
            .and_then(|t| t.bon.get("ShotVisual"))
            .filter(|v| **v != -1);
        if let Some(v) = shot {
            return u16::try_from(*v).unwrap_or(0);
        }
        self.custom_named(kind, name)
            .map_or(0, |c| u16::try_from(c.palette).unwrap_or(0))
    }

    /// Вид ракеты для плёнки: у ракеты своего орудия — вид с тем же звуком пуска, то есть с блоком его основной графики;
    /// без блока — торпеда или ракета.
    pub fn missile_look(&self, m: &crate::missile::Missile) -> u8 {
        match self.custom_named(m.kind, &m.name) {
            Some(c) => match look(&c.graphics[0]) {
                ShotEffect::Block(n @ 0..=17) => 50 + n,
                _ if c.shot == "Torpedo" => crate::missile::TORPEDO,
                _ => crate::missile::ROCKET3,
            },
            None => m.kind,
        }
    }

    /// Описание своего орудия под номером выбора `n` ([`FIRST`]).
    pub(crate) fn custom_numbered(&self, n: u8) -> Option<&CustomWeapon> {
        self.ai
            .custom_weapons
            .get(usize::from(n.checked_sub(FIRST)?))
    }

    /// Средний размер орудия `n` — основа тяги размера.
    pub(crate) fn weapon_avg_size(&self, n: u8) -> f64 {
        if let Some(c) = self.custom_numbered(n) {
            return f64::from(c.avg_size);
        }
        self.rules
            .shop
            .item_avg_size
            .get(&format!("Weapon.{n}"))
            .copied()
            .unwrap_or(30.0)
    }

    /// Номер изобретения планеты, ограничивающего уровень орудия `n`.
    pub(crate) fn weapon_invention(&self, n: u8) -> usize {
        match self.custom_numbered(n) {
            Some(c) => usize::from(c.invention).min(19),
            None => crate::ai::shop::weapon_invention(n),
        }
    }

    /// Имена орудия `n` в `Equipments` микромодулей: своё имя (`Wkk` или имя описания) и классы урона.
    pub fn weapon_tokens(&self, n: u8) -> Vec<String> {
        match self.custom_numbered(n) {
            Some(c) => c.module_tokens(),
            None => self.rules.shop.module_tokens(n + 49),
        }
    }

    /// Имена вида предмета для `Equipments` микромодуля; у своего орудия — имя описания и классы урона.
    pub(crate) fn module_tokens(&self, it: &GearItem) -> Vec<String> {
        match self.custom_of(it) {
            Some(c) => c.module_tokens(),
            None => self.rules.shop.module_tokens(it.kind),
        }
    }

    /// Орудие «не продаётся, ремонт за узлы» — см. [`node_weapon`].
    pub(crate) fn node_weapon(&self, it: &GearItem) -> bool {
        node_weapon(&self.ai.custom_weapons, it)
    }

    /// Новый предмет снаряжения вида `kind` (орудие — `OFFER_WEAPON` с номером `weapon`): обычный — функция А, своё орудие — те же формулы по полям описания.
    pub(crate) fn new_gear(
        &self,
        kind: u8,
        weapon: u8,
        level: i32,
        size: i32,
        owner: u8,
        id: u32,
    ) -> GearItem {
        let economy = &self.rules.balance.economy;
        if kind == crate::ai::shop::OFFER_WEAPON
            && let Some(c) = self.custom_numbered(weapon)
        {
            let lv = level.clamp(1, 8) as u8;
            return crate::loot::custom_weapon_item(economy, c, lv, size, owner, id);
        }
        crate::loot::equipment_with(
            (&self.rules.shop, economy),
            kind,
            weapon,
            level,
            size,
            owner,
            id,
        )
    }
}

/// Рисунок по имени блока `Weapon.<имя>`. У `PDTurret` своя трасса.
/// `MissileHit` — рисунок только «области» ([`World::weapon_area`]).
fn look(name: &str) -> ShotEffect {
    match name.strip_prefix("Weapon.").unwrap_or(name) {
        "Nine" => ShotEffect::Nine,
        "PDTurret" => ShotEffect::PdTurret,
        "Shock" => ShotEffect::Shock,
        "AuraEffect" => ShotEffect::Aura,
        n => n.parse().map_or(ShotEffect::NoGraph, ShotEffect::Block),
    }
}

/// Дробное «по цифрам» — множитель урона строкой скрипта и числа
/// `Artefacts.NumericValues`: каждое действие округляется до `f32`, `1.35` — это 1,3499999; разделитель — точка или
/// запятая. Таблицы `Lang.dat` так же читает `mv-data`.
pub(crate) fn by_digits(s: &str) -> f64 {
    let (mut v, mut div) = (0f32, 0f32);
    for c in s.chars() {
        match c.to_digit(10) {
            Some(d) if div == 0.0 => v = v * 10.0 + d as f32,
            Some(d) => {
                v += d as f32 / div;
                div *= 10.0;
            }
            None if div == 0.0 && matches!(c, '.' | ',') => div = 10.0,
            None => {}
        }
    }
    f64::from(if s.contains('-') { -v } else { v })
}

/// Описание по обычному орудию `kind` (50…67): числа — таблицы уровней правил, вид выстрела и метки — `Lang.dat`
/// (`Items.Weapon.Stats.<k>`), без него — таблицы движка, те же, что у обычного орудия в бою. Иной `kind` — `None`.
pub fn from_vanilla(t: &ShopTables, lang: &CfgTree, kind: u8) -> Option<CustomWeapon> {
    if !(50..=67).contains(&kind) {
        return None;
    }
    let k = kind - 49;
    let one = |p: &str| crate::loot::level_value(t, &format!("Weapon.{k}.{p}"), 1);
    let fight = |p: &str| crate::combat::stock_param(t, kind, p);
    let rd = |x: f64| x.round_ties_even() as i32;
    let mut levels = [1.0; 8];
    for (i, l) in levels.iter_mut().enumerate() {
        let v = crate::loot::level_value(t, &format!("Weapon.{k}.mWeaponDamage"), i as i32 + 1);
        if v != 0.0 {
            *l = v;
        }
    }
    let stats = |p: &str| lang.get(&format!("Items.Weapon.Stats.{k}.{p}"));
    let (shot, shots) = match stats("ShotType") {
        Some(s) => parse_shot(s),
        None => {
            let (name, n) = t.guns.shot(kind)?.name();
            (name.into(), n)
        }
    };
    let flags = match stats("DamageSet") {
        Some(s) => stock_flags(s),
        None => t.guns.marks(kind),
    };
    Some(CustomWeapon {
        name: String::new(),
        kind: KIND,
        hash: 0,
        tech: one("TechLevel").clamp(0.0, 255.0) as u8,
        invention: crate::ai::shop::weapon_invention(k) as u8,
        k_cost: one("kCost"),
        dmg_min: rd(one("MinDamage")),
        dmg_max: rd(one("MaxDamage")),
        avg_size: t
            .item_avg_size
            .get(&format!("Weapon.{k}"))
            .map_or(30, |x| rd(*x)),
        avg_range: rd(one("AverageRadius")),
        shot_speed: rd(fight("Speed")),
        missile_range: rd(fight("MissileRadius")),
        missile_vmax: rd(fight("MissileMaxSpeed")),
        missile_vmin: rd(fight("MissileMinSpeed")),
        missile_hit: fight("MissileChanceToBeHit").clamp(0.0, 255.0) as u8,
        flags,
        shots,
        attacks: stats("AttackCount")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1),
        radius2: fight("SecondaryDamageRadius"),
        drop: stats("MiningFactor")
            .and_then(|s| s.parse().ok())
            .unwrap_or(crate::rocks::MINING[usize::from(k - 1)].into()),
        levels,
        graphics: [
            format!("Weapon.{}", kind - 50),
            match kind {
                58 => "Weapon.Nine",
                62 => "Weapon.12",
                _ => "Weapon.NoGraph",
            }
            .into(),
            if kind == 63 {
                "Weapon.13"
            } else if matches!(shot.as_str(), "Torpedo" | "Missile" | "Rocket") {
                "Weapon.MissileHit"
            } else {
                ""
            }
            .into(),
        ],
        shot,
        palette: 0,
        availability: stock_availability(k),
        planet_kind: kind,
    })
}

impl CustomWeapon {
    /// Имена в `Equipments` микромодулей: имя описания и каждый класс урона из `DamageSet`.
    fn module_tokens(&self) -> Vec<String> {
        crate::shopdata::gun_tokens(self.name.clone(), self.flags)
    }

    /// Вид выстрела, класс урона и метки оценки — в том же виде, что у обычных ([`buy::gun_info`]).
    pub(crate) fn info(&self) -> (Shot, u8, u8) {
        buy::gun_info(Shot::named(&self.shot, self.shots.max(1)), self.flags)
    }

    /// Число боя под именем ключа `Items.Weapon.Stats` — как у обычного орудия (`combat::weapon_param`).
    pub(crate) fn param(&self, key: &str) -> f64 {
        match key {
            "Speed" => self.shot_speed.into(),
            "SecondaryDamageRadius" => self.radius2,
            "MissileRadius" => self.missile_range.into(),
            "MissileMaxSpeed" => self.missile_vmax.into(),
            "MissileMinSpeed" => self.missile_vmin.into(),
            "MissileChanceToBeHit" => self.missile_hit.into(),
            _ => 0.0,
        }
    }

    /// Ракетное орудие (`Torpedo`, `Missile`, `Rocket`) — с зарядами.
    pub fn ammo(&self) -> bool {
        matches!(self.shot.as_str(), "Torpedo" | "Missile" | "Rocket")
    }
}
