//! Предметы: общая часть, снаряжение и хвост по виду, все поля по порядку файла.

use super::{Drone, Field, Io, L32, Module, OptStr, Target, record};
use crate::sav::Result;
use crate::sav::shot::{CUSTOM_WEAPON, WEAPON_FIRST, WEAPON_LAST};

/// Наибольший вид предмета.
pub const ITEM_KIND_MAX: u8 = 75;

/// Предмет в списке: `u8` вид и запись этого вида.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawItem {
    pub kind: u8,
    pub body: ItemBody,
}

impl Field for RawItem {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.kind.io(io)?;
        self.body.io_kind(io, self.kind)
    }
}

/// Спутник-разведчик без внешнего байта вида: запись вида 73.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SatelliteNoKind(pub ItemBody);

impl Field for SatelliteNoKind {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.0.io_kind(io, 73)
    }
}

/// Запись предмета без внешнего байта вида.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemBody {
    /// Имя своего орудия мода — только у вида 68, перед общей частью.
    pub weapon_name: String,
    pub common: ItemCommon,
    /// Товары (виды 0–7): количество и «естественный».
    pub goods: (i32, bool),
    /// Снаряжение — у видов 8 и дальше.
    pub equip: Equipment,
    pub tail: ItemTail,
}

record! {
    /// Общая часть предмета.
    pub struct ItemCommon {
        id: u32,
        kind: u8,
        x: f32,
        y: f32,
        size: i32,
        owner: u8,
        price: u32,
        destroy: i32,
        custom_name: OptStr,
        no_drop: u8,
    }
}

record! {
    /// Снаряжение.
    pub struct Equipment {
        faction: OptStr,
        config_name: OptStr,
        installed: bool,
        condition: f32,
        broken: bool,
        slot: u8,
        mm: Module,
        special: Module,
        extra: L32<(Module, i32)>,
        dom_series: u8,
    }
}

record! {
    /// Хвост артефакта по конфигу (виды 8, 9).
    pub struct ConfigArtTail {
        nums: [i32; 3],
        strs: [OptStr; 3],
    }
}

record! {
    /// Топливный бак (43): техника, топливо, ёмкость.
    pub struct TankTail {
        tech: u8,
        fuel: u16,
        cap: u8,
    }
}

record! {
    /// Двигатель (44): техника, скорость, дальность прыжка, выход мощности.
    pub struct EngineTail {
        tech: u8,
        speed: i32,
        jump: u8,
        out: u8,
    }
}

record! {
    /// Захват (48): техника, сила, дальность, скорости.
    pub struct HookTail {
        tech: u8,
        power: u16,
        range: u16,
        vmin: f32,
        vmax: f32,
    }
}

record! {
    /// Хлам, квестовый предмет (70): текст, три числа.
    pub struct UselessTail {
        text: String,
        data: [i32; 3],
    }
}

record! {
    /// Спутник-разведчик: вид, место, планета, три скорости разведки, износ за день.
    pub struct SatelliteTail {
        kind: u8,
        place: i32,
        planet: u32,
        speed: [u8; 3],
        wear: f32,
    }
}

record! {
    /// Карта сокровищ (74): планета, три строки.
    pub struct TreasureTail {
        planet: u32,
        texts: [String; 3],
    }
}

/// Корпус.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HullTail {
    pub durability: i32,
    pub tech: u8,
    pub armor: u8,
    pub hull_kind: u8,
    pub series: i32,
    /// Контрольная сумма имени серии — только при серии ≠ −1.
    pub series_crc: u32,
    pub pirate_built: bool,
    pub flagship: u8,
    pub shields: bool,
    pub interceptors: bool,
    pub energy: i32,
    pub energy_max: i32,
    /// Перехватчики — только при признаке.
    pub icpt: (u32, u8, u8),
}

impl Field for HullTail {
    fn io<I: Io>(&mut self, io: &mut I) -> Result<()> {
        self.durability.io(io)?;
        self.tech.io(io)?;
        self.armor.io(io)?;
        self.hull_kind.io(io)?;
        self.series.io(io)?;
        if self.series != -1 {
            self.series_crc.io(io)?;
        } else if io.reading() {
            self.series_crc = 0;
        }
        self.pirate_built.io(io)?;
        self.flagship.io(io)?;
        self.shields.io(io)?;
        self.interceptors.io(io)?;
        self.energy.io(io)?;
        self.energy_max.io(io)?;
        if self.interceptors {
            self.icpt.io(io)?;
        } else if io.reading() {
            self.icpt = (0, 0, 0);
        }
        Ok(())
    }
}

/// Орудие. Боезапас есть или нет по виду выстрела (правило [`super::Ctx::has_ammo`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeaponTail {
    pub tech: u8,
    pub range: u16,
    pub dmg_min: i32,
    pub dmg_max: i32,
    pub target: Target,
    pub ammo: Option<(u32, u32)>,
}

impl WeaponTail {
    fn io_ammo<I: Io>(&mut self, io: &mut I, ammo: bool) -> Result<()> {
        self.tech.io(io)?;
        self.range.io(io)?;
        self.dmg_min.io(io)?;
        self.dmg_max.io(io)?;
        self.target.io(io)?;
        if !io.reading() && self.ammo.is_some() != ammo {
            return Err(io.fail(format!(
                "орудие: боезапас {} при правиле «{}»",
                if self.ammo.is_some() {
                    "есть"
                } else {
                    "нет"
                },
                if ammo { "есть" } else { "нет" }
            )));
        }
        if ammo {
            self.ammo.get_or_insert((0, 0)).io(io)?;
        } else {
            self.ammo = None;
        }
        Ok(())
    }
}

/// Хвост предмета по виду.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ItemTail {
    /// Товары и предметы без хвоста (10–22, 24, 26–41, 71).
    #[default]
    None,
    /// 8, 9.
    ConfigArt(ConfigArtTail),
    /// 23: мощность передатчика.
    Transmitter(i32),
    /// 25.
    Drone(Box<Drone>),
    /// 42.
    Hull(HullTail),
    /// 43.
    Tank(TankTail),
    /// 44.
    Engine(EngineTail),
    /// 45: техника, дальность.
    Radar(u8, u16),
    /// 46: техника, мощность.
    Scanner(u8, u8),
    /// 47: техника, очки ремонта.
    Droid(u8, u8),
    /// 48.
    Hook(HookTail),
    /// 49: техника, коэффициент урона.
    Defense(u8, f32),
    /// 50–68.
    Weapon(WeaponTail),
    /// 69, 75: число в стопке, «россыпь».
    Stack(i32, bool),
    /// 70.
    Useless(UselessTail),
    /// 72: ёмкость, топливо.
    Cistern(u8, i32),
    /// 73.
    Satellite(SatelliteTail),
    /// 74.
    Treasure(TreasureTail),
}

impl ItemTail {
    fn for_kind(kind: u8) -> Option<ItemTail> {
        Some(match kind {
            8 | 9 => ItemTail::ConfigArt(ConfigArtTail::default()),
            10..=22 | 24 | 26..=41 | 71 => ItemTail::None,
            23 => ItemTail::Transmitter(0),
            25 => ItemTail::Drone(Box::default()),
            42 => ItemTail::Hull(HullTail::default()),
            43 => ItemTail::Tank(TankTail::default()),
            44 => ItemTail::Engine(EngineTail::default()),
            45 => ItemTail::Radar(0, 0),
            46 => ItemTail::Scanner(0, 0),
            47 => ItemTail::Droid(0, 0),
            48 => ItemTail::Hook(HookTail::default()),
            49 => ItemTail::Defense(0, 0.0),
            WEAPON_FIRST..=WEAPON_LAST | CUSTOM_WEAPON => ItemTail::Weapon(WeaponTail::default()),
            69 | 75 => ItemTail::Stack(0, false),
            70 => ItemTail::Useless(UselessTail::default()),
            72 => ItemTail::Cistern(0, 0),
            73 => ItemTail::Satellite(SatelliteTail::default()),
            74 => ItemTail::Treasure(TreasureTail::default()),
            _ => return None,
        })
    }

    fn fits(&self, kind: u8) -> bool {
        ItemTail::for_kind(kind)
            .is_some_and(|t| std::mem::discriminant(&t) == std::mem::discriminant(self))
    }
}

impl ItemBody {
    pub fn io_kind<I: Io>(&mut self, io: &mut I, kind: u8) -> Result<()> {
        if kind > ITEM_KIND_MAX {
            return Err(io.fail(format!("вид предмета {kind} больше {ITEM_KIND_MAX}")));
        }
        if kind == CUSTOM_WEAPON {
            self.weapon_name.io(io)?;
        } else if io.reading() {
            self.weapon_name.clear();
        }
        if !io.reading() && self.common.kind != kind {
            return Err(io.fail(format!(
                "предмет {}: вид в общей части {}, снаружи {kind}",
                self.common.id, self.common.kind
            )));
        }
        self.common.io(io)?;
        if self.common.kind != kind {
            return Err(io.fail(format!(
                "предмет {}: вид внутри записи {}, снаружи {kind}",
                self.common.id, self.common.kind
            )));
        }
        if kind <= 7 {
            if io.reading() {
                self.equip = Equipment::default();
                self.tail = ItemTail::None;
            }
            return self.goods.io(io);
        }
        self.equip.io(io)?;
        if io.reading() {
            self.tail = ItemTail::for_kind(kind)
                .ok_or_else(|| io.fail(format!("вид предмета {kind}: нет правила")))?;
        } else if !self.tail.fits(kind) {
            return Err(io.fail(format!(
                "предмет {}: вид {kind} и хвост записи расходятся",
                self.common.id
            )));
        }
        match &mut self.tail {
            ItemTail::None => Ok(()),
            ItemTail::ConfigArt(t) => t.io(io),
            ItemTail::Transmitter(p) => p.io(io),
            ItemTail::Drone(d) => d.io(io),
            ItemTail::Hull(h) => h.io(io),
            ItemTail::Tank(t) => t.io(io),
            ItemTail::Engine(e) => e.io(io),
            ItemTail::Radar(t, r) => {
                t.io(io)?;
                r.io(io)
            }
            ItemTail::Scanner(t, p) | ItemTail::Droid(t, p) => {
                t.io(io)?;
                p.io(io)
            }
            ItemTail::Hook(h) => h.io(io),
            ItemTail::Defense(t, k) => {
                t.io(io)?;
                k.io(io)
            }
            ItemTail::Weapon(w) => {
                let ammo = io
                    .ctx()
                    .has_ammo(kind, &self.weapon_name)
                    .map_err(|e| io.fail(e))?;
                w.io_ammo(io, ammo)
            }
            ItemTail::Stack(n, loose) => {
                n.io(io)?;
                loose.io(io)
            }
            ItemTail::Useless(u) => u.io(io),
            ItemTail::Cistern(c, f) => {
                c.io(io)?;
                f.io(io)
            }
            ItemTail::Satellite(s) => s.io(io),
            ItemTail::Treasure(t) => t.io(io),
        }
    }
}
