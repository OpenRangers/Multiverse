//! Свой артефакт мода: шаблон —
//! блок `Artefacts.CustomArtefacts.<блок>` в `Lang.dat`, имя блока — в имени предмета. В сейве признаков нет, они
//! читаются из шаблона при каждом обращении.
//!
//! - `NoWear` ≠ 0 — вид 9 (не изнашивается), иначе 8; `Size` — вес при создании (нет — 10).
//! - `CountsAs` — «считается за вид»: короткое имя обычного вида 10…22, 26…34, 36…41, точное равенство строк; иначе — «по
//!   конфигу».
//! - `SharedUse` ≠ 0 (только при подошедшем `CountsAs`) — общая группа с тем видом: запрет надеть два одинаковых.
//! - `SharedEffect` ≠ 0 (при `CountsAs`) — действует как тот вид ([`World::art_effect_kind`], [`World::art_acts`]): во
//!   всех местах действия артефактов мира (масса, радар, сканер, крюк, анализатор, артефактор, защита от энергии и
//!   ракет, жар звезды, дроп, быстрые стойки, форсаж, био, спад состояний, оценка урона ИИ).

use crate::combat_events::mark;
use crate::model::*;
use crate::shipcmd::own_hull;
use crate::storage_page::ART_NAMES;

/// Вид снаряжения `item` усиливает артефакт вида `kind` — без орудий с их метками.
fn amplifier(item: u8, kind: u8) -> bool {
    match kind {
        10 | 22 | 28 | 31 => item == 42,
        11 => item == 43,
        12 | 32 | 34 => item == 44,
        13 | 33 => item == 44 || item == 42,
        14 | 40 => item == 45,
        15 | 21 => item == 46,
        16 => item == 47,
        17 => (43..=68).contains(&item),
        18 => item == 48,
        19 | 26 | 36 => item == 49,
        _ => false,
    }
}

/// «Ничей» предмет: владелец 6 и пустая своя фракция.
fn ownerless(it: &GearItem) -> bool {
    it.owner == 6 && it.faction.is_empty()
}

/// Признаки шаблона своего артефакта.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArtTemplate {
    pub no_wear: bool,
    pub size: i32,
    pub counts_as: Option<u8>,
    pub shared_use: bool,
    pub shared_effect: bool,
}

/// Группа артефакта для запрета двух одинаковых: обычный вид (и свой с общей группой) —
/// вид; свой без общей группы — имя шаблона.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtGroup {
    Kind(u8),
    Block(String),
}

/// Вид, за который может «считаться» свой артефакт.
fn countable(kind: u8) -> bool {
    matches!(kind, 10..=22 | 26..=34 | 36..=41)
}

impl World {
    /// Шаблон `Artefacts.CustomArtefacts.<block>`.
    pub fn art_template(&self, block: &str) -> ArtTemplate {
        let key = |k: &str| {
            self.cfg_lang
                .get(&format!("Artefacts.CustomArtefacts.{block}.{k}"))
                .map(|v| v.trim().to_string())
        };
        let flag = |k: &str| {
            key(k)
                .and_then(|v| v.parse::<i64>().ok())
                .is_some_and(|v| v != 0)
        };
        let counts_as = key("CountsAs").and_then(|n| {
            ART_NAMES
                .iter()
                .position(|a| *a == n)
                .map(|i| i as u8 + 8)
                .filter(|&k| countable(k))
        });
        ArtTemplate {
            no_wear: flag("NoWear"),
            size: key("Size")
                .and_then(|v| v.parse::<i32>().ok())
                .unwrap_or(10),
            counts_as,
            shared_use: counts_as.is_some() && flag("SharedUse"),
            shared_effect: counts_as.is_some() && flag("SharedEffect"),
        }
    }

    /// Есть ли шаблон у блока `block` (хоть один его ключ).
    pub(crate) fn art_template_known(&self, block: &str) -> bool {
        !block.is_empty()
            && self
                .cfg_lang
                .block(&format!("Artefacts.CustomArtefacts.{block}"))
                .is_some()
    }

    /// «Считается за вид» у своего артефакта (8, 9); у прочих — `None`.
    pub fn art_counts_as(&self, it: &GearItem) -> Option<u8> {
        matches!(it.kind, 8 | 9)
            .then(|| self.art_template(&it.name).counts_as)
            .flatten()
    }

    /// Вид раскладки артефактов.
    pub fn art_arrange_kind(&self, it: &GearItem) -> u8 {
        self.art_counts_as(it).unwrap_or(it.kind)
    }

    /// Группа артефакта для запрета двух одинаковых.
    pub fn art_group(&self, it: &GearItem) -> ArtGroup {
        if !matches!(it.kind, 8 | 9) {
            return ArtGroup::Kind(it.kind);
        }
        let t = self.art_template(&it.name);
        match t.counts_as {
            Some(k) if t.shared_use => ArtGroup::Kind(k),
            _ => ArtGroup::Block(it.name.clone()),
        }
    }

    /// Вид, чьё действие у артефакта (`SharedEffect`): свой с общим действием — вид `CountsAs`, прочие — свой вид.
    pub fn art_effect_kind(&self, it: &GearItem) -> u8 {
        if matches!(it.kind, 8 | 9) {
            let t = self.art_template(&it.name);
            if t.shared_effect
                && let Some(k) = t.counts_as
            {
                return k;
            }
        }
        it.kind
    }

    /// Предмет действует как вид `kind`: сам этого вида или свой артефакт мода (8, 9) с общим
    /// действием (`SharedEffect`) этого вида.
    pub fn art_acts(&self, it: &GearItem, kind: u8) -> bool {
        it.kind == kind || (matches!(it.kind, 8 | 9) && self.art_effect_kind(it) == kind)
    }

    /// Артефакт вида `kind` усилен: надет усилитель
    /// его вида — предмет с владельцем 6 и пустой своей фракцией ([`World::amplifies`]); свой корпус надет всегда, и без
    /// отметки. Есть ли действующие
    /// артефакты этого вида, проверяет вызывающий (множитель берётся на их число).
    pub fn art_amplified(&self, s: &Ship, kind: u8) -> bool {
        let hull = own_hull(&s.gear.equipment);
        (s.gear.equipment.iter())
            .any(|i| (i.installed || Some(i.id) == hull) && self.amplifies(i, kind))
    }

    pub fn amplifies(&self, it: &GearItem, kind: u8) -> bool {
        if !ownerless(it) {
            return false;
        }
        amplifier(it.kind, kind)
            || match kind {
                26 | 27 => self.gun_class_marks(it) & mark::ENERGY != 0,
                29 | 30 => self.gun_class_marks(it) & mark::SPLINTER != 0,
                41 => self.missile_gun(it),
                _ => false,
            }
    }

    /// Усиленные артефакты корабля для рамки `…Ex`: надет, не сломан, усилен. `by_record` — вид по записи
    /// предмета (сканер: свои 8 и 9 не усиливаются), иначе — действующий (свой артефакт — за засчитанный вид).
    pub fn amplified_arts(&self, s: &Ship, by_record: bool) -> Vec<u32> {
        s.gear
            .artifacts
            .iter()
            .filter(|a| a.installed && !a.broken)
            .filter(|a| {
                let kind = if by_record {
                    a.kind
                } else {
                    self.art_effect_kind(a)
                };
                self.art_amplified(s, kind)
            })
            .map(|a| a.id)
            .collect()
    }

    /// Виды артефактов, которым предмет `it` годится усилителем, — маска `1 << вид`.
    pub fn amp_kinds(&self, it: &GearItem) -> u64 {
        (10..=41u8)
            .filter(|&k| self.amplifies(it, k))
            .fold(0, |m, k| m | 1 << k)
    }

    /// Эффект вида `kind`, у которого усилителей по таблице несколько, усилен своим предметом вида `item`: у выхода
    /// двигателя (13) и скорости (33) — двигатель, у защиты от жара и мест орудий — корпус.
    pub(crate) fn amplified_by(s: &Ship, kind: u8, item: u8) -> bool {
        let hull = own_hull(&s.gear.equipment);
        (s.gear.equipment.iter())
            .filter(|i| i.installed || Some(i.id) == hull)
            .any(|i| i.kind == item && ownerless(i) && amplifier(i.kind, kind))
    }

    /// Число действующих артефактов с указанным действием: целые и надетые; радар (14), сканер (15), анализатор (20) и
    /// био-артефакт (39) при действующем артефакторе (38) — и лежащие в трюме.
    ///
    /// Для трюма в сутках звёзд и галактики нужны два артефактора, в подготовке, на экранах, в разговорах и в функциях
    /// скриптов вне суток хватает одного.
    pub(crate) fn active_artifacts(&self, s: &Ship, kind: u8) -> usize {
        const ARTEFACTOR: u8 = 38;
        let acts = |k: u8, held: bool| {
            s.gear
                .artifacts
                .iter()
                .filter(|a| (a.installed || held) && !a.broken && self.art_acts(a, k))
                .count()
        };
        let held = matches!(kind, 14 | 15 | 20 | 39)
            && !s.gear.artifacts.is_empty()
            && acts(ARTEFACTOR, false) > usize::from(self.two_artefactors);
        acts(kind, held)
    }

    /// Число `Artefacts.NumericValues.<key>`: дробные игра читает по цифрам, у целых итог тот же;
    /// ключа нет — `fallback`.
    pub(crate) fn artifact_number(&self, (key, fallback): (&str, f64)) -> f64 {
        self.cfg_lang
            .block("Artefacts.NumericValues")
            .and_then(|b| b.get(key))
            .map_or(fallback, crate::custom_weapons::by_digits)
    }

    /// Число артефакта `base`, при усилении плюс `extra`.
    pub(crate) fn art_value(&self, amplified: bool, base: (&str, f64), extra: (&str, f64)) -> f64 {
        self.artifact_number(base)
            + if amplified {
                self.artifact_number(extra)
            } else {
                0.0
            }
    }

    /// Множитель артефакта вида `kind`: `base`, при усилении (`Self::art_amplified`) плюс `extra`.
    pub(crate) fn artifact_factor(
        &self,
        s: &Ship,
        kind: u8,
        base: (&str, f64),
        extra: (&str, f64),
    ) -> f64 {
        self.art_value(self.art_amplified(s, kind), base, extra)
    }

    pub(crate) fn artifact_bonus(
        &self,
        s: &Ship,
        kind: u8,
        base: (&str, f64),
        extra: (&str, f64),
    ) -> f64 {
        let count = self.active_artifacts(s, kind);
        if count == 0 {
            0.0
        } else {
            count as f64 * self.artifact_factor(s, kind, base, extra)
        }
    }

    /// Вид своего артефакта по шаблону: 9 при `NoWear`, иначе 8.
    pub fn art_kind_of(&self, block: &str) -> u8 {
        if self.art_template(block).no_wear {
            9
        } else {
            8
        }
    }
}
