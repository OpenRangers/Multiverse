use crate::model::{StarId, World};
use std::cell::RefCell;

#[derive(Debug, Default)]
pub(crate) struct Counts {
    pub full: u64,
    pub partial: u64,
    pub immediate: u64,
    pub deferred: u64,
    pub raids: u64,
    pub invasions: u64,
    pub hyper: u64,
    pub mission: u64,
    pub after: u64,
    pub aim_pass: u64,
    pub aim_sets: u64,
    pub aimed: u64,
}
#[derive(Default)]
struct Stats([Counts; 2]);
impl Drop for Stats {
    fn drop(&mut self) {
        for (name, c) in ["other", "script"].iter().zip(&self.0) {
            eprintln!("LP_STARS {name} {c:?}");
        }
    }
}
thread_local! { static TOTAL:RefCell<Stats>=RefCell::default(); }

pub(crate) fn record(w: &World, star: StarId, f: impl FnOnce(&mut Counts)) {
    let here = crate::scripts::script_player(w)
        .and_then(|id| w.ships.get(&id))
        .is_some_and(|s| s.star == star);
    TOTAL.with_borrow_mut(|stats| f(&mut stats.0[usize::from(here)]));
}
