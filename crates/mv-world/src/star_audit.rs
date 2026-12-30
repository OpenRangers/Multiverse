//! Журнал общей части хода. Точный список чтения переиспользуемой
//! части лежит в opening_batch. Остальной расчёт всегда имеет право на
//! весь мир, в том числе через скрипты. Здесь измеряем его по стадиям,
//! без оптимистического предположения о независимости даже при нуле записей.
use crate::{Brain, StarId, World};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering::Relaxed;

pub type Counts = BTreeMap<(&'static str, &'static str), usize>;

pub(crate) struct Snapshot {
    rng: u32,
    counters: [u32; 6],
    news: (u32, usize),
    actions: (u64, usize),
    battles: Vec<(StarId, bool, bool)>,
    relations: Vec<(bool, u32, Vec<u8>)>,
}

impl Snapshot {
    fn read(w: &World) -> Self {
        Self {
            rng: w.ai.rng,
            counters: [
                w.next_ship_id,
                w.next_list_pos,
                w.ai.next_ship_id,
                w.ai.next_item_id,
                w.ai.next_missile,
                w.ai.next_hole,
            ],
            news: (w.ai.next_news_id, w.ai.news_ids.len()),
            actions: (w.act_runs, w.script_requests.len()),
            battles: w
                .stars
                .iter()
                .map(|(&id, s)| (id, s.ai.battle, s.ai.rewards_pending))
                .collect(),
            relations: w
                .ships
                .iter()
                .filter(|(_, s)| !s.ai.relations.is_empty())
                .map(|(&id, s)| (false, id, s.ai.relations.clone()))
                .chain(
                    w.planets
                        .iter()
                        .filter(|(_, p)| !p.ai.relations.is_empty())
                        .map(|(&id, p)| (true, id, p.ai.relations.clone())),
                )
                .collect(),
        }
    }

    pub(crate) fn begin(w: &mut World, brain: &mut dyn Brain, id: StarId) -> Option<Self> {
        brain.star_audit()?;
        let old = Self::read(w);
        w.ships.start_audit(id);
        Some(old)
    }

    pub(crate) fn measure(
        &mut self,
        w: &mut World,
        brain: &mut dyn Brain,
        id: StarId,
        phase: &'static str,
        last: bool,
    ) {
        let access = w.ships.end_audit();
        let end = Self::read(w);
        if let Some(log) = brain.star_audit() {
            for (key, seen) in [
                ("stars", true),
                ("read_other", access.foreign.load(Relaxed)),
                ("map_access", access.scan.load(Relaxed)),
                ("write_other", access.write),
                ("write_map", access.bulk),
                ("read_relation", access.relation.load(Relaxed)),
                ("relations", self.relations != end.relations),
                ("rng", self.rng != end.rng),
                ("ids", self.counters != end.counters),
                ("news", self.news != end.news),
                ("actions", self.actions != end.actions),
                ("battles", self.battles != end.battles),
            ] {
                *log.entry((phase, key)).or_default() += usize::from(seen);
            }
        }
        if !last {
            *self = end;
            w.ships.start_audit(id);
        }
    }
}
