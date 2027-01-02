//! Исследование необитаемых планет партией: чей прогресс и чьи зонды с находками. Два выбора хоста:
//!
//! - **прогресс** ([`World::private_survey`]): конкурирующий — у планеты один счёт исследованных клеток, открытое одним второй раз не откроешь; индивидуальный — у
//!   каждого свой счёт ([`Survey::done`]) и своя доля каждой находки ([`Survey::taken`]), как в одиночной игре. Находка
//!   остаётся на планете, пока свою долю не забрали все игроки партии; последнему — сам предмет, прочим — такой же с
//!   новым номером. Предмет, привязанный к скрипту, один на партию: достаётся первому;
//! - **зонды и находки** ([`World::private_probes`]): общие (по умолчанию) — любой снимает и переставляет любой зонд и
//!   берёт любую открытую находку; приватные — чужой зонд виден, но не берётся, а находка, открытая зондом другого
//!   игрока ([`Survey::opener`]), не видна вовсе.
//!
//! Орбиты у партии одни в обоих режимах: на орбите один зонд. Все орбиты заняты приватными зондами других — своего
//! поставить некуда, и планету не исследовать. Два зонда на одной орбите бывают только в партиях, начатых до решения:
//! первым считается свой.
//!
//! Мир (поиск, скрипты, цели кладов) по-прежнему читает счёт планеты [`Planet::surface`]; при индивидуальном прогрессе в
//! нём наибольшее среди игроков.

use crate::cmd::Reject;
use crate::model::*;
use crate::planet_finds::find_open;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Исследование планеты игроками.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Survey {
    /// Исследовано до включения индивидуального прогресса — у каждого, кто сам ещё не исследовал.
    #[serde(default)]
    pub common: [i32; 3],
    /// Исследовано игроком по видам клеток (индивидуальный прогресс).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub done: BTreeMap<ShipId, [i32; 3]>,
    /// Чьи доли находки уже забраны (индивидуальный прогресс): номер предмета → корабли.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub taken: BTreeMap<u32, BTreeSet<ShipId>>,
    /// Чей зонд открыл клетку находки (конкурирующий прогресс): номер предмета → корабль.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub opener: BTreeMap<u32, ShipId>,
}

/// Находка планеты глазами игрока: место в [`Planet::finds`]; открыта ли и чьей долей (у закрытой — `None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenFind {
    pub index: usize,
    pub open: Option<ShipId>,
}

/// Исследовано по видам — счёт планеты.
fn done_of(p: &Planet) -> [i32; 3] {
    [p.surface[1], p.surface[3], p.surface[5]]
}

/// Открыта ли находка при счёте `done`.
fn open_at(f: &PlanetFind, done: [i32; 3]) -> bool {
    !f.blocked && done[usize::from(f.terrain.min(2))] >= f.cell
}

impl World {
    /// Прогресс исследования планет: конкурирующий или индивидуальный. При создании и загрузке партии.
    /// Исследованное до включения индивидуального — у всех; при возврате к конкурирующему остаётся наибольшее, а
    /// находки, долю которых уже кто-то забрал, уходят.
    pub fn set_private_survey(&mut self, private: bool) {
        if private == self.private_survey {
            return;
        }
        self.private_survey = private;
        let old = std::mem::take(&mut self.surveys);
        if private {
            self.surveys = self
                .planets
                .values()
                .filter(|p| done_of(p) != [0; 3])
                .map(|p| {
                    let s = Survey {
                        common: done_of(p),
                        ..Survey::default()
                    };
                    (p.id, s)
                })
                .collect();
            return;
        }
        for (pid, s) in old {
            if let Some(p) = self.planets.get_mut(&pid) {
                p.finds.retain(|f| !s.taken.contains_key(&f.item.id));
            }
        }
    }

    /// Зонды и находки: общие или приватные. При создании и загрузке партии.
    pub fn set_private_probes(&mut self, private: bool) {
        self.private_probes = private;
    }

    /// Корабли игроков партии — и тех, кто после загрузки ещё не вошёл.
    fn crew(&self) -> BTreeSet<ShipId> {
        self.players
            .values()
            .map(|p| p.ship)
            .chain(self.player_ships_free.iter().copied())
            .collect()
    }

    /// Исследовано клеток планеты `pid` по видам (вода, суша, горы) для игрока `sid`.
    pub fn explored(&self, sid: ShipId, pid: PlanetId) -> [i32; 3] {
        let Some(p) = self.planets.get(&pid) else {
            return [0; 3];
        };
        if !self.private_survey || !self.party_ship(sid) {
            return done_of(p);
        }
        self.surveys
            .get(&pid)
            .map_or([0; 3], |s| s.done.get(&sid).copied().unwrap_or(s.common))
    }

    /// Находки планеты `pid`, о которых игрок `sid` может знать: открытые ему и закрытые (их показывает анализатор).
    /// Чужих при приватных находках и уже забранных своих в списке нет.
    pub fn finds_for(&self, sid: ShipId, pid: PlanetId) -> Vec<SeenFind> {
        let Some(p) = self.planets.get(&pid) else {
            return Vec::new();
        };
        let survey = self.surveys.get(&pid);
        let crew = self.crew();
        let mine = self.explored(sid, pid);
        let seen = |f: &PlanetFind| -> Option<Option<ShipId>> {
            if !self.private_survey {
                let open = find_open(p, f);
                let alien = survey
                    .and_then(|s| s.opener.get(&f.item.id))
                    .is_some_and(|o| *o != sid && crew.contains(o));
                return (!(open && alien && self.private_probes)).then_some(open.then_some(sid));
            }
            let left = |s: ShipId| {
                !survey
                    .and_then(|v| v.taken.get(&f.item.id))
                    .is_some_and(|t| t.contains(&s))
            };
            if left(sid) && open_at(f, mine) {
                return Some(Some(sid));
            }
            // Общие находки: доля другого игрока, открытая им.
            if !self.private_probes
                && let Some(&o) = crew
                    .iter()
                    .find(|&&o| o != sid && left(o) && open_at(f, self.explored(o, pid)))
            {
                return Some(Some(o));
            }
            left(sid).then_some(None)
        };
        p.finds
            .iter()
            .enumerate()
            .filter_map(|(index, f)| seen(f).map(|open| SeenFind { index, open }))
            .collect()
    }

    /// Может ли находка планеты ещё достаться игроку `sid` (оценка клада, карта сокровищ).
    pub(crate) fn treasures_for(&self, sid: ShipId, pid: PlanetId) -> Vec<&GearItem> {
        let Some(p) = self.planets.get(&pid) else {
            return Vec::new();
        };
        if !self.private_survey && !self.private_probes {
            return p.finds.iter().map(|f| &f.item).collect();
        }
        self.finds_for(sid, pid)
            .into_iter()
            .map(|s| &p.finds[s.index].item)
            .collect()
    }

    /// Забрать находку `seen` ([`World::finds_for`]) с планеты `pid`: предмет — берущему.
    pub(crate) fn pick_find(&mut self, pid: PlanetId, seen: SeenFind) -> Option<GearItem> {
        let id = self.planets.get(&pid)?.finds.get(seen.index)?.item.id;
        if self.private_survey && self.item_link_script(id).is_none() {
            let crew = self.crew();
            let taken = self
                .surveys
                .entry(pid)
                .or_default()
                .taken
                .entry(id)
                .or_default();
            taken.extend(seen.open);
            if !crew.is_subset(taken) {
                let mut item = self.planets[&pid].finds[seen.index].item.clone();
                item.id = self.take_item_id();
                if item.kind == crate::loot::TRANCLUCATOR {
                    self.copy_packed_drone(id, item.id);
                }
                return Some(item);
            }
        }
        let item = self.planets.get_mut(&pid)?.finds.remove(seen.index).item;
        if let Some(s) = self.surveys.get_mut(&pid) {
            s.taken.remove(&id);
            s.opener.remove(&id);
        }
        Some(item)
    }

    /// Зонд игрока `sid` за сутки прошёл планету `pid` со скоростями `speed`: сколько клеток открыл.
    pub(crate) fn survey_step(&mut self, sid: ShipId, pid: PlanetId, speed: [u8; 3]) -> i32 {
        let mut done = self.explored(sid, pid);
        let private = self.private_survey;
        let Some(p) = self.planets.get_mut(&pid) else {
            return 0;
        };
        let mut opened = 0;
        for (k, step) in speed.into_iter().enumerate() {
            let old = done[k];
            let new = old
                .saturating_add(i32::from(step))
                .min(p.surface[2 * k])
                .max(old);
            if new == old {
                continue;
            }
            opened += new - old;
            done[k] = new;
            p.surface[2 * k + 1] = p.surface[2 * k + 1].max(new);
            if private {
                continue;
            }
            for f in &p.finds {
                if usize::from(f.terrain.min(2)) == k && f.cell > old && f.cell <= new {
                    let s = self.surveys.entry(pid).or_default();
                    s.opener.insert(f.item.id, sid);
                }
            }
        }
        if private && opened > 0 {
            let s = self.surveys.entry(pid).or_default();
            s.done.insert(sid, done);
        }
        opened
    }

    /// Счёт исследованного планеты задан целиком — для всех игроков: скрипт поставил `v` клеток вида `k`.
    pub(crate) fn set_explored(&mut self, pid: PlanetId, k: usize, v: i32) {
        let Some(p) = self.planets.get_mut(&pid) else {
            return;
        };
        p.surface[2 * k + 1] = v;
        if self.private_survey {
            let s = self.surveys.entry(pid).or_default();
            s.common[k] = v;
            for d in s.done.values_mut() {
                d[k] = v;
            }
        }
    }

    /// Счётчики планеты сброшены на 0: у игроков — тоже, открытые прежде находки снова закрыты и ничьи.
    pub(crate) fn survey_reset(&mut self, pid: PlanetId) {
        if let Some(s) = self.surveys.get_mut(&pid) {
            s.common = [0; 3];
            s.done.clear();
            s.opener.clear();
        }
    }

    /// Зонд на орбите `orbit` планеты `pid`: чей и его место в списке зондов хозяина; свой — первым.
    pub(crate) fn probe_on(
        &self,
        sid: ShipId,
        pid: PlanetId,
        orbit: u8,
    ) -> Option<(ShipId, usize)> {
        self.probes_over(sid, pid)
            .into_iter()
            .find(|(_, _, z)| {
                z.satellite
                    .as_ref()
                    .is_some_and(|t| t.place == i32::from(orbit))
            })
            .map(|(o, i, _)| (o, i))
    }

    /// Зонды партии на орбитах планеты `pid`: хозяин, место в его списке, зонд; свои — первыми.
    pub fn probes_over(&self, sid: ShipId, pid: PlanetId) -> Vec<(ShipId, usize, &GearItem)> {
        let mut crew = self.crew();
        crew.remove(&sid);
        std::iter::once(sid)
            .chain(crew)
            .filter_map(|o| self.ships.get(&o).map(|s| (o, s)))
            .flat_map(|(o, s)| {
                (s.ai.satellites.iter().enumerate())
                    .filter(move |(_, z)| z.satellite.as_ref().is_some_and(|t| t.planet == pid))
                    .map(move |(i, z)| (o, i, z))
            })
            .collect()
    }

    /// Можно ли игроку `sid` тронуть зонд хозяина `owner`: свой — всегда, чужой — при общих зондах.
    pub(crate) fn may_touch_probe(
        &self,
        sid: ShipId,
        owner: ShipId,
        no: Reject,
    ) -> Result<(), Reject> {
        if owner == sid || !self.private_probes {
            Ok(())
        } else {
            Err(no)
        }
    }
}
