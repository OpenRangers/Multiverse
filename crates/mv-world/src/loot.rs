use crate::ai::buy::Shot;
use crate::ai::shop::{GEAR_BLOCKS, OFFER_WEAPON};
use crate::cfgtree::CfgTree;
use crate::model::*;
use crate::shopdata::ShopTables;
use crate::storage_page::ART_NAMES;
use std::sync::Arc;

/// Пулы случайной добычи.
pub const POOL_ARCADE: u8 = 0;
pub const POOL_TREASURE: u8 = 1;
pub const POOL_REWARD: u8 = 2;
pub const POOL_ANY: u8 = 3;

/// Владелец «никто».
pub const OWNER_NOBODY: u8 = 6;

/// Сдвиг зерна артефакта-награды: планетный квест, планетарный бой, задание правительства и церемония освобождения.
pub const REWARD_QUEST_SALT: u32 = 172_334_671;
pub const REWARD_CEREMONY_SALT: u32 = 123_424_767;

/// Дальность орудия по уровню.
pub(crate) const RANGE_BY_LEVEL: [f64; 8] = [0.9, 0.95, 0.95, 1.0, 1.0, 1.05, 1.05, 1.1];

/// Множитель цены по владельцу `Ф`.
pub const OWNER_PRICE: [f64; 8] = [0.7, 0.9, 1.0, 1.15, 1.3, 1.0, 1.0, 0.8];

/// Артефакт вида 10…41: базовый вес, `a…b`, `в₀…в₁`, `ц₀…ц₁`, `м`.
pub(crate) type ArtRow = (i32, i32, i32, f64, f64, i32, i32, f64);

pub(crate) const ART: [ArtRow; 32] = [
    (12, 1, 5, 1.0, 2.0, 1500, 3000, 3.0),
    (4, 1, 5, 1.0, 2.0, 1500, 3000, 3.0),
    (12, 1, 5, 1.0, 2.0, 2000, 3000, 3.0),
    (7, 1, 5, 1.0, 2.0, 1000, 2000, 3.0),
    (10, 1, 3, 1.0, 2.0, 1000, 1500, 3.0),
    (8, 1, 2, 1.0, 2.0, 500, 1000, 3.0),
    (10, 1, 4, 1.0, 2.0, 1500, 3000, 3.0),
    (3, 1, 4, 1.0, 2.0, 2000, 4000, 2.0),
    (3, 1, 3, 1.0, 2.0, 500, 1000, 3.0),
    (12, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (5, 1, 2, 1.0, 2.0, 500, 1000, 2.0),
    (10, 1, 3, 1.0, 2.0, 1500, 3000, 2.0),
    (20, 1, 3, 1.0, 3.0, 1000, 2500, 3.0),
    (3, 1, 2, 1.0, 3.0, 500, 1500, 3.0),
    (5, 1, 2, 1.0, 6.0, 1000, 2000, 2.0),
    (50, 1, 3, 1.0, 4.0, 1000, 2000, 3.0),
    (5, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (8, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (5, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (10, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (5, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (6, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (6, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (7, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (5, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (3, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (9, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (7, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (3, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (2, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
    (15, 1, 9, 1.0, 4.0, 1500, 2500, 3.0),
    (10, 1, 5, 1.0, 2.0, 1500, 2500, 3.0),
];

/// Показатели «прочих» артефактов для своего вида. Базовый вес берётся из блока.
pub(crate) const CUSTOM_ART: ArtRow = (0, 1, 5, 1.0, 2.0, 1500, 2500, 3.0);

/// Передатчик и транклюкатор.
pub const TRANSMITTER: u8 = 23;
pub const TRANCLUCATOR: u8 = 25;

/// `Round` игры: к ближайшему, половина — к чётному.
fn rd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// `Десятки(x) = ⌊Round(x)/10⌋·10`.
pub(crate) fn rd10(x: f64) -> i64 {
    rd(x).div_euclid(10) * 10
}

/// Показатель орудия на множитель уровня: множитель и произведение — `f32`.
/// Дальность орудия 3 на уровнях 6 и 7 — 367, а не 368.
fn by_level(x: f64, k: f64) -> i64 {
    rd(f64::from(x as f32 * k as f32))
}

/// `Si[a, b](s)`.
fn si(a: i32, b: i32, s: u32) -> i32 {
    a + (s % (b - a + 1).max(1) as u32) as i32
}

pub(crate) fn custom_weapon_item(
    economy: &crate::balance::Economy,
    cw: &crate::custom_weapons::CustomWeapon,
    level: u8,
    size: i32,
    owner: u8,
    id: u32,
) -> GearItem {
    let lv = i32::from(level).clamp(1, 8);
    let lvf = f64::from(lv);
    let sz = f64::from(size.max(1));
    let wd = cw.levels[lv as usize - 1];
    let mut it = GearItem {
        kind: crate::custom_weapons::KIND,
        name: cw.name.clone(),
        size,
        owner,
        tech: level,
        condition: 100.0,
        id,
        ..GearItem::default()
    };
    it.dmg_min = by_level(f64::from(cw.dmg_min), wd) as i32;
    it.dmg_max = by_level(f64::from(cw.dmg_max), wd) as i32;
    it.range = by_level(f64::from(cw.avg_range), economy.gear_range[lv as usize - 1])
        .clamp(0, 65_535) as u16;
    if cw.ammo() {
        let n = (economy.item_value.ammo_level * lv + economy.item_value.ammo) as u32;
        it.ammo = Some((n, n));
    }
    let remap_size = crate::speed::lerp_clamped(
        f64::from(cw.avg_size.max(1)) / sz,
        economy.item_value.size_min,
        1.0,
        economy.item_value.size_max,
        economy.item_value.small,
    );
    let price = rd10(
        remap_size
            * crate::speed::lerp_clamped(lvf, 1.0, 1.0, 8.0, economy.item_value.high)
            * cw.k_cost
            * economy.item_value.gun
            * economy.owner_price[usize::from(owner.min(7))],
    );
    it.price = price.clamp(0, i64::from(i32::MAX)) as i32;
    it
}

/// Число `n` (1…8) таблицы уровня `key` (`Lang.dat`); нет таблицы — 0.
pub(crate) fn level_value(t: &ShopTables, key: &str, n: i32) -> f64 {
    t.item_levels
        .get(key)
        .and_then(|x| x.get(usize::try_from(n - 1).ok()?))
        .copied()
        .unwrap_or(0.0)
}

pub fn equipment(
    tables: &ShopTables,
    kind: u8,
    weapon: u8,
    level: i32,
    size: i32,
    owner: u8,
    id: u32,
) -> GearItem {
    equipment_with(
        (tables, &Default::default()),
        kind,
        weapon,
        level,
        size,
        owner,
        id,
    )
}
pub fn equipment_with(
    (tables, economy): (&ShopTables, &crate::balance::Economy),
    kind: u8,
    weapon: u8,
    level: i32,
    size: i32,
    owner: u8,
    id: u32,
) -> GearItem {
    use crate::ai::view::{DROID, HOOK};
    use crate::speed::{ENGINE, TANK};
    const RADAR: u8 = 45;
    const SCANNER: u8 = 46;
    const DEFENSE: u8 = 49;
    let lv = level.clamp(1, 8);
    let lvf = f64::from(lv);
    let sz = f64::from(size.max(1));
    let f = economy.owner_price[usize::from(owner.min(7))];
    let mut it = GearItem {
        size,
        owner,
        tech: lv as u8,
        condition: 100.0,
        id,
        ..GearItem::default()
    };
    let remap_size = |base: f64| {
        crate::speed::lerp_clamped(
            base / sz,
            economy.item_value.size_min,
            1.0,
            economy.item_value.size_max,
            economy.item_value.small,
        )
    };
    let price = if kind == OFFER_WEAPON {
        let k = weapon.clamp(1, 18);
        let key = |p: &str| format!("Weapon.{k}.{p}");
        let one = |p: &str| level_value(tables, &key(p), 1);
        let base = tables
            .item_avg_size
            .get(&format!("Weapon.{k}"))
            .copied()
            .unwrap_or(30.0);
        let wd = level_value(tables, &key("mWeaponDamage"), lv);
        it.kind = 49 + k;
        it.dmg_min = by_level(one("MinDamage"), wd) as i32;
        it.dmg_max = by_level(one("MaxDamage"), wd) as i32;
        it.range = by_level(one("AverageRadius"), economy.gear_range[lv as usize - 1]) as u16;
        if tables.guns.shot(it.kind).is_some_and(Shot::ammo) {
            let n = (economy.item_value.ammo_level * lv + economy.item_value.ammo) as u32;
            it.ammo = Some((n, n));
        }
        rd10(
            remap_size(base)
                * crate::speed::lerp_clamped(lvf, 1.0, 1.0, 8.0, economy.item_value.high)
                * one("kCost")
                * economy.item_value.gun
                * f,
        )
    } else {
        let block = GEAR_BLOCKS[usize::from(kind.clamp(43, 49) - 43)];
        let base = tables.item_avg_size.get(block).copied().unwrap_or(40.0);
        let lvl = |p: &str| level_value(tables, &format!("{block}.{p}"), lv);
        it.kind = kind;
        match kind {
            TANK => {
                // `Round(вес / AverageSize · 20 + mCapacity)`: умножение первым — без ошибки деления.
                let cap = rd(sz * economy.item_value.capacity / base + lvl("mCapacity"));
                it.cap = cap.clamp(0, 255) as u8;
                it.fuel = u32::from(it.cap);
            }
            ENGINE => {
                it.speed = rd(lvl("mSpeed")) as i32;
                it.jump = rd(lvl("mJump")).clamp(0, 255) as u8;
                it.out = 100;
            }
            RADAR => it.radar = rd(lvl("mRadius")).clamp(0, 65535) as u16,
            SCANNER => {
                let d = level_value(tables, "DefGenerator.mDef", lv);
                it.scanner = (rd(100.0 * d) + 1).clamp(0, 255) as u8;
            }
            DROID => it.droid = rd(lvl("mRepair")).clamp(0, 255) as u8,
            HOOK => {
                it.hook_power = rd(lvl("mMass")).clamp(0, 65535) as u16;
                it.hook_range = rd(lvl("mRadius")).clamp(0, 65535) as u16;
                let (far, close) = (lvl("mSpeedFar"), lvl("mSpeedClose"));
                it.hook_min = far.min(close);
                it.hook_max = far.max(close);
            }
            // `mDef` в таблице — `f32`, вычитание — в двойной точности, итог — `f32` (сейвы: 0,84000003 при `mDef` 0,16).
            DEFENSE => it.defense = Some(f64::from((1.0 - f64::from(lvl("mDef") as f32)) as f32)),
            _ => {}
        }
        if kind == TANK {
            rd10(sz / base * lvf * lvf * economy.item_value.device * f)
        } else {
            rd10(remap_size(base) * lvf * lvf * economy.item_value.device * f)
        }
    };
    it.price = price.clamp(0, i64::from(i32::MAX)) as i32;
    it
}

/// Вес артефакта вида `kind` с номером `id`: базовый +
/// `Round(Si[a, b](id·317 847) · remap(вес корпуса игрока; 375 → в₀, 1000 → в₁))` (без игрока — без прибавки), затем
/// `Round(вес · к(L4))` — произведение в `f32`, как таблица уровней: вес 10 при
/// `к = 0,85` — ровно 8,5 → 8, как в сейвах (`c281_A` 608, `lan185en25b_A` 649; в `f64` от `f32`-коэффициента было бы 9).
pub fn artifact_size(kind: u8, id: u32, hull: Option<f64>, l4: u8) -> i32 {
    artifact_weight(
        ART[usize::from(kind.clamp(10, 41) - 10)],
        id,
        hull,
        crate::levels::k_term(l4),
        (375.0, 1000.0),
    )
}

fn artifact_weight(
    (base, a, b, v0, v1, ..): ArtRow,
    id: u32,
    hull: Option<f64>,
    factor: f64,
    bounds: (f64, f64),
) -> i32 {
    let mut size = f64::from(base);
    if let Some(h) = hull {
        let k = crate::econ::remap(h, bounds.0, bounds.1, v0, v1);
        size += (f64::from(si(a, b, id.wrapping_mul(317_847))) * k).round_ties_even();
    }
    let k = factor as f32;
    f64::from(size as f32 * k).round_ties_even() as i32
}

/// Цена артефакта (п. 4, 5): `Десятки(Si[ц₀, ц₁](id + 135 671) · remap(Т; 4 → 1, 8 → м))`, затем `Десятки(цена · к(L1))`.
pub fn artifact_price(kind: u8, id: u32, tech: i32, l1: u8) -> i64 {
    artifact_cost(
        ART[usize::from(kind.clamp(10, 41) - 10)],
        id,
        tech,
        crate::levels::k_term(l1),
        (4.0, 8.0),
    )
}

fn artifact_cost(
    (.., c0, c1, m): ArtRow,
    id: u32,
    tech: i32,
    factor: f64,
    bounds: (f64, f64),
) -> i64 {
    let p = rd10(
        f64::from(si(c0, c1, id.wrapping_add(135_671)))
            * crate::econ::remap(f64::from(tech), bounds.0, bounds.1, 1.0, m),
    );
    rd10(p as f64 * factor)
}

pub fn loot_kind(_pool: u8, z: u32) -> u8 {
    10 + (z % 32) as u8
}

enum LootKind<'a> {
    Artifact(u8),
    Custom(&'a str),
    Useless(&'a str),
}

fn loot_pool(cfg: &CfgTree, pool: u8) -> Vec<LootKind<'_>> {
    const FLAGS: [&str; 3] = ["CanBeABDrop", "CanBeTreasure", "CanBeReward"];
    let flags = FLAGS
        .get(usize::from(pool))
        .map_or(FLAGS.as_slice(), std::slice::from_ref);
    let eligible = |block: Option<&CfgTree>, default| {
        flags.iter().any(|flag| {
            block.and_then(|b| b.get(flag)).map_or(default, |value| {
                value.trim().parse::<i64>().is_ok_and(|n| n > 0)
            })
        })
    };
    let mut kinds = Vec::new();
    for (index, name) in ART_NAMES.iter().enumerate().skip(2) {
        if eligible(cfg.block(&format!("Artefacts.{name}")), true) {
            kinds.push(LootKind::Artifact(index as u8 + 8));
        }
    }
    for (path, custom) in [("Artefacts.CustomArtefacts", true), ("UselessItems", false)] {
        if let Some(group) = cfg.block(path) {
            // Дописанное модами — последним.
            for (name, block) in group.blocks() {
                if eligible(Some(block), false) {
                    kinds.push(if custom {
                        LootKind::Custom(name)
                    } else {
                        LootKind::Useless(name)
                    });
                }
            }
        }
    }
    kinds
}

fn loot_choice<T>(pool: &[T], z: u32) -> Option<&T> {
    pool.get((z as usize).checked_rem(pool.len())?)
}

/// Пул кладов для генератора галактики. Из всех свойств выбранного
/// предмета на тяги влияет только создание дрона транклюкатора.
#[derive(Clone, Debug)]
pub struct TreasurePool(Vec<bool>);

impl TreasurePool {
    pub fn from_cfg(cfg: &CfgTree) -> Self {
        Self(
            loot_pool(cfg, POOL_TREASURE)
                .into_iter()
                .map(|k| matches!(k, LootKind::Artifact(TRANCLUCATOR)))
                .collect(),
        )
    }

    /// None — нет ни одного предмета, тяг укладки тоже нет.
    pub fn drone(&self, z: u32) -> Option<bool> {
        loot_choice(&self.0, z).copied()
    }
}

impl Default for TreasurePool {
    fn default() -> Self {
        Self::from_cfg(&CfgTree::default())
    }
}

/// Цены предметов дрона, кроме корпуса (первого в списке), и артефактов, надетых и нет.
fn drone_worth(drone: &Ship) -> i64 {
    let hull = usize::from(crate::drone::has_hull(drone));
    let gear = drone.gear.equipment.iter().skip(hull);
    gear.chain(&drone.gear.artifacts)
        .map(|item| i64::from(item.price))
        .sum()
}

impl World {
    /// Функция Б: случайная добыча пула `pool`, владельца `owner`, по зерну `z`; `receiver` —
    /// игрок, который получает предмет (вес артефакта — от его корпуса; решение сервера для кооператива).
    pub fn loot(
        &mut self,
        pool: u8,
        owner: u8,
        z: u32,
        receiver: Option<ShipId>,
    ) -> Option<GearItem> {
        let mut it = self.loot_look(pool, owner, z, receiver)?;
        self.take_item_id();
        self.pack_new_drone(&mut it);
        Some(it)
    }

    /// Видов добычи в пуле `pool`.
    pub(crate) fn loot_len(&self, pool: u8) -> u32 {
        loot_pool(&self.cfg_lang, pool).len() as u32
    }

    /// Предмет, который выдала бы [`World::loot`] сейчас, — без номера предмета, дрона и тяг ГПСЧ; цена транклюкатора — без снаряжения дрона.
    pub(crate) fn loot_look(
        &self,
        pool: u8,
        owner: u8,
        z: u32,
        receiver: Option<ShipId>,
    ) -> Option<GearItem> {
        let cfg = Arc::clone(&self.cfg_lang);
        let id = self.ai.next_item_id;
        let kinds = loot_pool(&cfg, pool);
        // У пустого списка нет выбранного элемента.
        Some(match *loot_choice(&kinds, z)? {
            LootKind::Artifact(kind) => self.artifact_look(kind, owner, receiver),
            LootKind::Custom(block) => self.custom_art_look(block, owner, receiver),
            LootKind::Useless(block) => GearItem {
                owner,
                ..self.parcel_item(block, id)
            },
        })
    }

    /// Артефакт-награда планеты `planet`: `salt` — [`REWARD_QUEST_SALT`] или [`REWARD_CEREMONY_SALT`].
    pub fn reward_artifact(
        &mut self,
        planet: PlanetId,
        salt: u32,
        receiver: Option<ShipId>,
    ) -> Option<GearItem> {
        let p = self.planets.get(&planet)?;
        let z = (p.seed.wrapping_add(self.day as i32)
            / self.rules.balance.economy.item_value.period) as u32;
        let owner = p.owner.clamp(0, 7) as u8;
        self.loot(POOL_REWARD, owner, z.wrapping_add(salt), receiver)
    }

    /// Создание артефакта вида `kind` 10…41: номер — счётчик предметов; вес —
    /// базовый + `Round(Si[a, b](id·317 847) · remap(вес корпуса игрока; 375 → в₀, 1000 → в₁))` (если игрок есть);
    /// цена — `Десятки(Si[ц₀, ц₁](id + 135 671) · remap(Т; 4 → 1, 8 → м))`; затем вес × `к(L4)`, цена × `к(L1)`
    /// (столбец «срок и опыт квестов»). Передатчик — мощность `Десятки(Si[100, 200](id·317 321))`; транклюкатор —
    /// дрон (цена += цены его снаряжения без корпуса).
    pub fn artifact(&mut self, kind: u8, owner: u8, receiver: Option<ShipId>) -> GearItem {
        let mut it = self.artifact_look(kind, owner, receiver);
        self.take_item_id();
        self.pack_new_drone(&mut it);
        it
    }

    /// Свой артефакт мода со следующим номером предмета; мир не меняется.
    fn custom_art_look(&self, block: &str, owner: u8, receiver: Option<ShipId>) -> GearItem {
        let id = self.ai.next_item_id;
        let template = self.art_template(block);
        let cfg = &self.rules.balance.artifacts;
        let mut row = cfg.other;
        row.0 = template.size;
        let l = |i: usize| self.ai.difficulty.get(i).copied().unwrap_or(0);
        let size = artifact_weight(
            row,
            id,
            self.loot_hull_size(receiver),
            self.rules.balance.difficulty.term(l(4)),
            cfg.hull,
        );
        let price = artifact_cost(
            row,
            id,
            crate::shopdata::tech_level(self),
            self.rules.balance.difficulty.term(l(1)),
            cfg.tech,
        );
        GearItem {
            kind: if template.no_wear { 9 } else { 8 },
            name: block.to_owned(),
            size,
            price: price.clamp(0, i64::from(i32::MAX)) as i32,
            owner,
            id,
            condition: 100.0,
            ..GearItem::default()
        }
    }

    /// Новому транклюкатору — дрон в запись предмета, к цене — его снаряжение.
    fn pack_new_drone(&mut self, it: &mut GearItem) {
        if it.kind != TRANCLUCATOR {
            return;
        }
        let drone = self.new_drone(0, it.owner);
        let price = i64::from(it.price) + drone_worth(&drone);
        self.drone_records.insert(it.id, drone);
        it.price = price.clamp(0, i64::from(i32::MAX)) as i32;
    }

    /// Артефакт со следующим номером предмета без дрона транклюкатора; мир не меняется.
    fn artifact_look(&self, kind: u8, owner: u8, receiver: Option<ShipId>) -> GearItem {
        let kind = kind.clamp(10, 41);
        let id = self.ai.next_item_id;
        let hull = self.loot_hull_size(receiver);
        let t = crate::shopdata::tech_level(self);
        let l = |i: usize| self.ai.difficulty.get(i).copied().unwrap_or(0);
        let cfg = &self.rules.balance.artifacts;
        let row = cfg.rows[usize::from(kind - 10)];
        let size = artifact_weight(
            row,
            id,
            hull,
            self.rules.balance.difficulty.term(l(4)),
            cfg.hull,
        );
        let price = artifact_cost(
            row,
            id,
            t,
            self.rules.balance.difficulty.term(l(1)),
            cfg.tech,
        );
        let mut it = GearItem {
            kind,
            size,
            owner,
            condition: 100.0,
            id,
            ..GearItem::default()
        };
        if kind == TRANSMITTER {
            it.power = rd10(f64::from(si(
                self.rules.balance.economy.item_value.power_min,
                self.rules.balance.economy.item_value.power_max,
                id.wrapping_mul(317_321),
            ))) as i32;
        }
        it.price = price.clamp(0, i64::from(i32::MAX)) as i32;
        it
    }

    /// Артефакт упаковки дрона `drone` — новый предмет: новый номер, базовая цена от
    /// него и нынешнего технологического уровня плюс цены предметов дрона; вес `size` и системное имя — артефакта дрона
    /// (веса нет — по правилу создания), владелец — владелец корпуса.
    pub(crate) fn packed_drone_item(
        &mut self,
        drone: &Ship,
        size: i32,
        name: String,
        receiver: ShipId,
    ) -> GearItem {
        let id = self.take_item_id();
        let l = |i: usize| self.ai.difficulty.get(i).copied().unwrap_or(0);
        let cfg = &self.rules.balance.artifacts;
        let row = cfg.rows[usize::from(TRANCLUCATOR - 10)];
        let size = if size > 0 {
            size
        } else {
            let hull = self.loot_hull_size(Some(receiver));
            let k = self.rules.balance.difficulty.term(l(4));
            artifact_weight(row, id, hull, k, cfg.hull)
        };
        let t = crate::shopdata::tech_level(self);
        let k = self.rules.balance.difficulty.term(l(1));
        let price = artifact_cost(row, id, t, k, cfg.tech) + drone_worth(drone);
        let hull = drone.gear.equipment.first();
        GearItem {
            id,
            kind: TRANCLUCATOR,
            size,
            name,
            price: price.clamp(0, i64::from(i32::MAX)) as i32,
            owner: hull.map_or(drone.owner.clamp(0, 7) as u8, |h| h.owner),
            condition: 100.0,
            ..GearItem::default()
        }
    }

    fn loot_hull_size(&self, receiver: Option<ShipId>) -> Option<f64> {
        receiver
            .and_then(|r| self.ships.get(&r))
            .or_else(|| self.ships.values().find(|s| self.is_player_ship(s)))
            .and_then(|s| {
                s.gear
                    .equipment
                    .iter()
                    .find(|i| i.kind == crate::speed::HULL)
            })
            .map(|h| f64::from(h.size))
    }
}
