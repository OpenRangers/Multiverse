//! `FITNESS`: строки файла `PlayerFit.txt` — текстовый блок параметров, как `CFG`:
//! отступ — табуляция, `имя=значение`, вложенный блок — `имя ^{` … `}`. Файл пишет клиент.

use super::super::Did;
use crate::ai::shop::GEAR_BLOCKS;
use crate::loot::TRANSMITTER;
use crate::model::*;
use crate::speed::{ENGINE, HULL, TANK};
use crate::storage_page::ART_NAMES;
use mv_script::value::float_text;

const VERSION: &str = "2.1.2500";
/// `Owner` по номеру 0…7.
const OWNERS: [&str; 8] = [
    "Maloc",
    "Peleng",
    "People",
    "Fei",
    "Gaal",
    "Kling",
    "None",
    "PirateClan",
];
/// `DomSeries`; у обычного предмета в поле 0, и это `Blazer`.
const SERIES: [&str; 3] = ["Blazer", "Keller", "Terron"];

type Fields = Vec<(&'static str, String)>;

fn yes(b: bool) -> String {
    if b { "True" } else { "False" }.into()
}

/// Имя вида (`IType`): оно же — имя блока у корпуса и оборудования.
fn type_name(kind: u8) -> String {
    match kind {
        HULL => "Hull".into(),
        43..=49 => GEAR_BLOCKS[usize::from(kind - 43)].into(),
        50..=67 => format!("W{:02}", kind - 49),
        crate::custom_weapons::KIND => "CustomWeapon".into(),
        8..=41 => ART_NAMES[usize::from(kind - 8)].into(),
        _ => String::new(),
    }
}

impl World {
    /// Надетое и любой корпус — в порядке списка, затем надетые артефакты.
    pub(in crate::cheat) fn cheat_fitness(&self, sid: ShipId, out: &mut Vec<String>) -> Did {
        let Some(s) = self.ships.get(&sid) else {
            return Did::Miss;
        };
        out.push(format!("GameVersion={VERSION}"));
        let kind = self.type_name(s).unwrap_or_default();
        out.push(format!("{kind}={}", s.name));
        let mut block = |name: String, fields: Fields| {
            out.push(format!("{name} ^{{"));
            out.extend(fields.iter().map(|(k, v)| format!("\t{k}={v}")));
            out.push("}".into());
        };
        let mut guns = 0;
        for it in &s.gear.equipment {
            let gun = crate::shipcmd::is_weapon(it.kind);
            if it.kind != HULL && !(it.installed && (gun || (43..=49).contains(&it.kind))) {
                continue;
            }
            guns += i32::from(gun);
            let name = if gun {
                format!("Weapon{guns}")
            } else {
                type_name(it.kind)
            };
            block(name, self.fit_fields(it));
        }
        let arts = s.gear.artifacts.iter().filter(|i| i.installed);
        for (it, n) in arts.zip(1..) {
            block(format!("Artefact{n}"), self.fit_fields(it));
        }
        Did::Done
    }

    /// Поля блока предмета. Вложенного блока корабля у надетого транклюкатора нет: дамп корабля не перенесён.
    fn fit_fields(&self, it: &GearItem) -> Fields {
        let module = |m: &Option<ModRef>| {
            let tpl = m.as_ref().and_then(|m| self.module_tpl(m));
            let name = tpl.map_or(String::new(), |t| t.name.clone());
            (m.as_ref().map_or(0, |m| m.index), name)
        };
        let mut f = Fields::new();
        if it.kind == crate::custom_weapons::KIND {
            f.push(("CustomType", it.name.clone()));
        }
        f.push(("IName", self.item_name(it)));
        f.push(("IType", type_name(it.kind)));
        f.push(("Owner", OWNERS[usize::from(it.owner.min(7))].into()));
        f.push(("Size", it.size.to_string()));
        f.push(("Cost", it.price.to_string()));
        f.push(("NoDrop", it.drop_ban().to_string()));
        let mut scripts = self.ai.scripts.scripts.iter();
        if let Some(r) = scripts.find(|r| r.items.iter().any(|i| i.id == it.id)) {
            f.push(("IScript", r.file.clone()));
        }
        f.push(("Durability", float_text(it.condition)));
        f.push(("Broken", yes(it.broken)));
        for (key, name_key, m) in [
            ("Bonus", "IBonusName", &it.mm),
            ("Special", "ISpecialName", &it.special),
        ] {
            let (n, name) = module(m);
            f.push((key, n.to_string()));
            if n != 0 {
                f.push((name_key, name));
            }
        }
        if !it.extra.is_empty() {
            let names: Vec<String> = it
                .extra
                .iter()
                .map(|(m, n)| self.fit_extra(m, *n))
                .collect();
            f.push(("IExtraSpecials", names.join(", ")));
        }
        let series = SERIES[usize::from(it.dom_series.min(2))];
        f.push(("DomSeries", series.into()));
        self.fit_own_fields(it, &mut f);
        f
    }

    /// Добавочный особый модуль: имя, `2xИмя`; без имени — `[имя блока]`, неизвестный — `<номер>`.
    fn fit_extra(&self, m: &ModRef, n: i32) -> String {
        let block = || {
            let blocks = self.cfg_lang.block("MicroModuls")?;
            let hash = crate::custom_weapons::name_hash;
            let mut names = blocks.blocks().map(|(name, _)| name);
            names.find(|b| hash(b) == m.hash).map(str::to_owned)
        };
        let name = match self.module_tpl(m) {
            None => format!("<{}>", m.index),
            Some(t) if t.name.is_empty() => format!("[{}]", block().unwrap_or_default()),
            Some(t) => t.name.clone(),
        };
        if n > 1 { format!("{n}x{name}") } else { name }
    }

    /// Последние поля — своего вида.
    fn fit_own_fields(&self, it: &GearItem, f: &mut Fields) {
        if crate::shipcmd::ARTIFACTS.contains(&it.kind) {
            match it.kind {
                TRANSMITTER => f.push(("Power", it.power.to_string())),
                8 | 9 => f.extend(
                    (["Data1", "Data2", "Data3"].into_iter()).zip(it.data.map(|x| x.to_string())),
                ),
                _ => {}
            }
            return;
        }
        f.push(("TechLevel", it.tech.to_string()));
        match it.kind {
            HULL => {
                f.push(("Armor", it.armor.to_string()));
                f.push(("ShipType", it.hull_kind.to_string()));
                f.push(("Series", it.series.map_or(-1, |s| s.0).to_string()));
                if it.series.is_some() {
                    let name = self.hull_series_name(it).unwrap_or_default();
                    f.push(("ISeriesName", name));
                }
                f.push(("BuiltByPirate", yes(it.pirate_built)));
            }
            TANK => {
                f.push(("Fuel", it.fuel.to_string()));
                f.push(("Capacity", it.cap.to_string()));
            }
            ENGINE => {
                f.push(("Speed", it.speed.to_string()));
                f.push(("Jump", it.jump_range().to_string()));
            }
            45 => f.push(("Radius", it.radar.to_string())),
            46 => f.push(("Power", it.scan_level().to_string())),
            47 => f.push(("Repair", it.droid.to_string())),
            48 => {
                f.push(("Power", it.hook_power.to_string()));
                f.push(("Radius", it.hook_range.to_string()));
                f.push(("SpeedMin", float_text(it.hook_min)));
                f.push(("SpeedMax", float_text(it.hook_max)));
            }
            // Доля снятого урона.
            49 => f.push(("Power", float_text(1.0 - it.defense.unwrap_or(1.0)))),
            _ => {
                let (left, top) = it.ammo.unwrap_or_default();
                f.push(("Radius", it.range.to_string()));
                f.push(("MinDamage", it.dmg_min.to_string()));
                f.push(("MaxDamage", it.dmg_max.to_string()));
                f.push(("Ammo", left.to_string()));
                f.push(("MaxAmmo", top.to_string()));
            }
        }
    }
}
