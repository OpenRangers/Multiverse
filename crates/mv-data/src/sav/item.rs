//! Предметы.

use super::Result;
use super::model::*;
use super::shot::{CUSTOM_WEAPON, WEAPON_FIRST, WEAPON_LAST, custom_shot_has_ammo};
use super::walk::Walker;

/// Наибольший вид предмета (`t_UselessCountableItem`).
const ITEM_KIND_MAX: u8 = 75;

impl Walker<'_> {
    // ----- предметы -----

    /// `item`: `u8` вид и запись предмета этого вида.
    pub(super) fn item(&mut self) -> Result<Item> {
        let kind = self.r.u8()?;
        self.c.items_with_kind += 1;
        self.item_of_kind(kind)
    }

    /// Спутник-разведчик без внешнего байта вида.
    pub(super) fn satellite_nokind(&mut self) -> Result<Item> {
        self.c.satellites_nokind += 1;
        self.item_of_kind(73)
    }

    fn item_of_kind(&mut self, kind: u8) -> Result<Item> {
        if kind > ITEM_KIND_MAX {
            return self
                .r
                .fail(format!("вид предмета {kind} больше {ITEM_KIND_MAX}"));
        }
        self.c.items_total += 1;
        // Вид 68: сначала имя орудия.
        let custom_weapon = if kind == CUSTOM_WEAPON {
            Some(self.r.wstr()?)
        } else {
            None
        };
        let mut it = self.item_common(kind)?;
        it.custom_weapon = custom_weapon;
        if kind <= 7 {
            // товары: количество, «естественный»
            it.count = self.r.i32()?;
            it.flag = self.r.bool()?;
            return Ok(it);
        }
        it.equip = Some(self.equipment()?);
        match kind {
            8 | 9 => {
                for d in &mut it.useless_data {
                    *d = self.r.i32()?;
                }
                for s in &mut it.art_text {
                    *s = self.r.optstr()?;
                }
            }
            10..=22 | 24 | 26..=41 | 71 => {}
            23 => it.transmitter_power = self.r.i32()?,
            25 => {
                // дрон: запись корабля без метки
                self.deeper()?;
                it.drone = Some(Box::new(self.ship_body(None, 5)?));
                self.depth -= 1;
            }
            42 => {
                let h = self.hull()?;
                it.tech = h.tech;
                it.hull = Some(h);
            }
            43 => {
                it.tech = self.r.u8()?;
                it.tank = Some(Tank {
                    fuel: self.r.u16()?,
                    cap: self.r.u8()?,
                });
            }
            44 => {
                it.tech = self.r.u8()?;
                it.engine = Some(Engine {
                    speed: self.r.i32()?,
                    jump: self.r.u8()?,
                    out: self.r.u8()?,
                });
            }
            45 => {
                it.tech = self.r.u8()?;
                it.radar = Some(self.r.u16()?);
            }
            46 => {
                it.tech = self.r.u8()?;
                it.scanner = Some(self.r.u8()?);
            }
            47 => {
                it.tech = self.r.u8()?;
                it.droid = Some(self.r.u8()?);
            }
            48 => {
                it.tech = self.r.u8()?;
                let power = self.r.u16()?;
                let range = self.r.u16()?;
                it.hook = Some((power, range));
                it.hook_speed = Some((self.r.f32()?, self.r.f32()?));
            }
            49 => {
                it.tech = self.r.u8()?;
                it.defense = Some(self.r.f32()?);
            }
            WEAPON_FIRST..=WEAPON_LAST | CUSTOM_WEAPON => {
                let ammo = if kind == CUSTOM_WEAPON {
                    let name = it.custom_weapon.as_deref().unwrap_or_default();
                    match self.custom.iter().find(|w| w.name == name) {
                        Some(w) => custom_shot_has_ammo(w.shot_kind),
                        None => {
                            return self.r.fail(format!(
                                "своё орудие «{name}» не найдено в таблице корня сейва"
                            ));
                        }
                    }
                } else {
                    self.shots.has_ammo(kind)
                };
                let w = self.weapon(ammo)?;
                it.tech = w.tech;
                it.weapon = Some(w);
            }
            69 | 75 => {
                it.count = self.r.i32()?;
                it.flag = self.r.bool()?;
            }
            70 => {
                it.useless_text = self.r.wstr()?;
                for d in &mut it.useless_data {
                    *d = self.r.i32()?;
                }
            }
            // Цистерна: ёмкость `u8`, топливо `i32` — в те же поля, что у бака.
            72 => {
                let cap = self.r.u8()?;
                let fuel = self.r.i32()?;
                it.tank = Some(Tank {
                    fuel: fuel.clamp(0, i32::from(u16::MAX)) as u16,
                    cap,
                });
            }
            73 => it.satellite = Some(self.satellite_tail()?),
            74 => {
                it.treasure = Some((
                    self.r.u32()?,
                    self.r.wstr()?,
                    [self.r.wstr()?, self.r.wstr()?],
                ));
            }
            _ => return self.r.fail(format!("вид предмета {kind}: нет правила")),
        }
        Ok(it)
    }

    /// Общая часть предмета.
    fn item_common(&mut self, outer_kind: u8) -> Result<Item> {
        let r = &mut self.r;
        let id = r.u32()?;
        let kind = r.u8()?;
        if kind != outer_kind {
            return r.fail(format!(
                "предмет {id}: вид внутри записи {kind}, снаружи {outer_kind}"
            ));
        }
        let x = r.f32()?;
        let y = r.f32()?;
        let size = r.i32()?;
        let owner = r.u8()?;
        let price = r.u32()?;
        let destroy = r.i32()?;
        let custom_name = r.optstr()?;
        let no_drop_n = r.u8()?;
        Ok(Item {
            kind,
            id,
            x,
            y,
            size,
            owner,
            price,
            custom_name,
            destroy,
            no_drop: no_drop_n != 0,
            no_drop_n,
            ..Item::default()
        })
    }

    /// Снаряжение.
    fn equipment(&mut self) -> Result<Equip> {
        let r = &mut self.r;
        let faction = r.optstr()?; // своя фракция
        let config_name = r.optstr()?; // имя блока конфига
        let installed = r.bool()?;
        let condition = r.f32()?;
        let broken = r.bool()?;
        let slot = r.u8()?;
        let mm = r.module()?; // микромодуль
        let special = r.module()?; // спецмодуль
        let n = r.n32()?;
        let mut extra = Vec::with_capacity(n);
        for _ in 0..n {
            let m = r.module()?;
            let count = r.i32()?;
            if let Some(m) = m {
                extra.push((m, count));
            }
        }
        let dom_series = r.u8()?; // серия доминаторов
        Ok(Equip {
            faction,
            config_name,
            dom_series,
            installed,
            condition,
            broken,
            slot,
            mm,
            special,
            extra,
        })
    }

    /// Корпус.
    fn hull(&mut self) -> Result<Hull> {
        let r = &mut self.r;
        let durability = r.i32()?;
        let tech = r.u8()?;
        let armor = r.u8()? as i8;
        let hull_kind = r.u8()?;
        let series = r.i32()?;
        let series_crc = if series != -1 { r.u32()? } else { 0 };
        let pirate_built = r.bool()?;
        let flagship = r.u8()?;
        let shields = r.bool()?;
        let interceptors = r.bool()?;
        let energy = r.i32()?;
        let energy_max = r.i32()?;
        let icpt = if interceptors {
            (r.u32()?, r.u8()?, r.u8()?)
        } else {
            (0, 0, 0)
        };
        if series != -1 {
            *self.c.hull_series.entry((series, series_crc)).or_default() += 1;
        }
        Ok(Hull {
            durability,
            tech,
            armor,
            hull_kind,
            series,
            series_crc,
            pirate_built,
            flagship,
            shields,
            interceptors,
            energy,
            energy_max,
            icpt,
        })
    }

    /// Орудие.
    fn weapon(&mut self, ammo: bool) -> Result<Weapon> {
        let r = &mut self.r;
        let tech = r.u8()?;
        let range = r.u16()?;
        let dmg_min = r.i32()?;
        let dmg_max = r.i32()?;
        let target = r.target()?;
        let ammo = if ammo {
            Some((r.u32()?, r.u32()?))
        } else {
            None
        };
        Ok(Weapon {
            tech,
            range,
            dmg_min,
            dmg_max,
            ammo,
            target,
        })
    }

    /// Хвост спутника-разведчика.
    /// Вид, место, планета, три скорости разведки, износ за день.
    fn satellite_tail(&mut self) -> Result<Satellite> {
        Ok(Satellite {
            kind: self.r.u8()?,
            place: self.r.i32()?,
            planet: self.r.u32()?,
            speed: [self.r.u8()?, self.r.u8()?, self.r.u8()?],
            wear: self.r.f32()?,
        })
    }
}
