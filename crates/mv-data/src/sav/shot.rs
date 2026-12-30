//! Правило боезапаса орудий.
//!
//! Есть ли у орудия вид 50–67 пара «боезапас, наибольший боезапас», в потоке не записано: это свойство вида
//! выстрела орудия в `Lang.dat`. Боезапас есть у «торпеды», «ракеты (missile)» и «ракеты (rocket)».

use crate::cfg::BlockPar;
use crate::{Error, Install, Result};

/// Первый вид предмета-орудия (`t_Weapon1`).
pub const WEAPON_FIRST: u8 = 50;
/// Последний вид стандартного орудия (`t_Weapon18`).
pub const WEAPON_LAST: u8 = 67;
/// Вид «своё орудие мода».
pub const CUSTOM_WEAPON: u8 = 68;

/// Виды стандартных орудий, у которых в сейве есть боезапас.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotTypes {
    ammo: [bool; 18],
}

/// Виды выстрела игры в порядке, в котором она ищет их по вхождению подстроки (первое найденное).
const SHOT_NAMES: [&str; 8] = [
    "Normal",
    "Splash",
    "Exploder",
    "AreaDamage",
    "Torpedo",
    "Missile",
    "Rocket",
    "Chain",
];

/// Есть ли боезапас у вида выстрела, названного в `Lang.dat` строкой `shot`.
pub fn shot_name_has_ammo(shot: &str) -> bool {
    match SHOT_NAMES.iter().find(|n| shot.contains(**n)) {
        Some(n) => matches!(*n, "Torpedo" | "Missile" | "Rocket"),
        None => false,
    }
}

impl ShotTypes {
    pub fn vanilla() -> Self {
        let mut ammo = [false; 18];
        for kind in [53u8, 64, 67] {
            ammo[usize::from(kind - WEAPON_FIRST)] = true;
        }
        Self { ammo }
    }

    /// По разобранному `Lang.dat` (с модами): параметр `Items.Weapon.Stats.<k>.ShotType`, k = вид − 49.
    pub fn from_lang(lang: &BlockPar) -> Result<Self> {
        let mut ammo = [false; 18];
        for (i, slot) in ammo.iter_mut().enumerate() {
            let path = format!("Items.Weapon.Stats.{}.ShotType", i + 1);
            let shot = lang.get(&path).ok_or_else(|| {
                Error::Other(format!(
                    "в Lang.dat нет параметра {path} (правило боезапаса)"
                ))
            })?;
            *slot = shot_name_has_ammo(shot);
        }
        Ok(Self { ammo })
    }

    /// `Lang.dat` установки (язык из `Install::lang`, со слоями активных модов).
    pub fn from_install(inst: &Install) -> Result<Self> {
        let lang = inst.lang.as_deref().ok_or_else(|| {
            Error::Other(format!(
                "{}: язык установки не найден — не знаю, где Lang.dat",
                inst.dir.display()
            ))
        })?;
        let tree = crate::cfg::load_layers(inst, &format!("{lang}\\Lang.dat"))?;
        Self::from_lang(&tree)
    }

    /// Есть ли боезапас у стандартного орудия `kind` (50–67); для прочих видов — нет.
    pub fn has_ammo(&self, kind: u8) -> bool {
        (WEAPON_FIRST..=WEAPON_LAST).contains(&kind) && self.ammo[usize::from(kind - WEAPON_FIRST)]
    }

    /// Виды 50–67 с боезапасом.
    pub fn ammo_kinds(&self) -> Vec<u8> {
        (WEAPON_FIRST..=WEAPON_LAST)
            .filter(|&k| self.has_ammo(k))
            .collect()
    }
}

impl Default for ShotTypes {
    fn default() -> Self {
        Self::vanilla()
    }
}

/// У своего орудия мода боезапас есть при виде выстрела 5 (торпеда), 6 или 7 (ракеты).
pub fn custom_shot_has_ammo(shot_kind: u8) -> bool {
    matches!(shot_kind, 5..=7)
}
