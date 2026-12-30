//! Тюремный квест в партии: у каждого севшего игрока — свой квест, отдельно от общего `World::tq_run`.
//!
//! - Проходит его только севший; остальные играют дальше, сутки мира идут без него, дни квеста мир не
//!   двигают.
//! - Залог: другой игрок на этой же планете в правительстве платит за него — севший сразу на свободе, квест снят.
//! - Гибель в тюремном квесте — квест заново с тем сроком, что оставался к гибели; по правилам хоста — штраф размером с
//!   залог.
//!
//! Весь код квеста (`planet_quest.rs`) работает с общим слотом `tq_run`: [`World::with_prison`] на время вызова ставит
//! туда квест севшего, а общий откладывает.

use crate::model::*;
use crate::speed::round_even;

/// Параметр «срок» тюремного квеста.
pub const PRISON_SENTENCE: usize = 2;

impl World {
    /// Тюремный квест игрока `p` — на время `f` в общем слоте `tq_run` (весь код квеста работает с ним); общий квест на
    /// это время откладывается. Кончился — убран, начался заново — на месте. `None` — у игрока тюремного квеста нет.
    pub fn with_prison<R>(&mut self, p: PlayerId, f: impl FnOnce(&mut World) -> R) -> Option<R> {
        let run = self.prison_runs.remove(&p)?;
        let general = self.tq_run.replace(run);
        let r = f(self);
        if let Some(run) = std::mem::replace(&mut self.tq_run, general) {
            self.prison_runs.insert(p, run);
        }
        Some(r)
    }

    /// Игрок `p` проходит тюремный квест.
    pub fn in_prison_quest(&self, p: PlayerId) -> bool {
        self.prison_runs.contains_key(&p)
    }

    /// Тюремные квесты, начатые (или начатые заново) и ещё не разосланные: забрать признак — экран рассылает сервер.
    pub fn take_prison_new(&mut self) -> Vec<PlayerId> {
        let mut v = Vec::new();
        for (&p, r) in &mut self.prison_runs {
            if r.take_new() {
                v.push(p);
            }
        }
        v
    }

    /// Тюремный квест игрока `p` начат (или начат заново) и не разослан — забрать признак.
    pub fn take_prison_new_of(&mut self, p: PlayerId) -> bool {
        self.prison_runs.get_mut(&p).is_some_and(|r| r.take_new())
    }

    /// Только что начатый в общем слоте тюремный квест — к квестам севших (снимок мира не хранится: гибель квест
    /// начинает заново, а не возвращает мир).
    pub(crate) fn park_prison_run(&mut self) {
        if self.tq_run.as_ref().is_some_and(|r| r.prison)
            && let Some(mut run) = self.tq_run.take()
        {
            run.drop_snapshot();
            self.prison_runs.insert(run.owner, run);
        }
    }

    pub fn park_saved_prison_run(&mut self) {
        self.park_prison_run();
    }

    /// После загрузки: квестам севших — файлы квестов из установки (как [`World::restore_quest`] общему); изменившийся —
    /// заново, с оставшимся сроком.
    pub fn restore_prison_runs(&mut self) -> Result<(), String> {
        let ps: Vec<PlayerId> = self.prison_runs.keys().copied().collect();
        for p in ps {
            if let Some(Err(e)) = self.with_prison(p, |w| w.restore_run(&mut |_| {}))
                && let Some(run) = self.prison_runs.remove(&p)
            {
                self.drop_lost_run(*run, &e);
            }
        }
        Ok(())
    }

    /// Оставшийся срок тюремного квеста игрока `p` (суток).
    pub fn prison_sentence(&self, p: PlayerId) -> Option<i32> {
        self.prison_runs
            .get(&p)
            .and_then(|r| r.param(PRISON_SENTENCE))
    }

    /// Цена залога корабля с оставшимся сроком `days`: `max(100, Round(W / (141 − T)))`, `T` зажат в
    /// 1…140; `W` — богатство корабля (у игрока — со складом и вкладом).
    pub fn bail_price(&self, days: i32, wealth: i64) -> i64 {
        let cap = self.rules.balance.authority.sentence;
        let t = f64::from(cap as i32 + 1 - days.clamp(1, cap as i32));
        (round_even(wealth.max(0) as f64 / t) as i64).max(self.rules.balance.authority.bail)
    }

    /// Гибель в тюремном квесте: по правилам хоста — штраф размером с залог при том же сроке, затем квест
    /// заново с оставшимся сроком `days`. Зовётся из исхода квеста, пока квест севшего стоит в общем слоте.
    pub(crate) fn prison_restart(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        planet: PlanetId,
        days: i32,
    ) {
        let mut fine = 0;
        if self.prison_death_fine
            && let Some(s) = self.ships.get(&sid)
        {
            fine = self.bail_price(days, self.wealth(s));
            if let Some(s) = self.ships.get_mut(&sid) {
                s.ai.money = (i64::from(s.ai.money) - fine).max(0) as u32;
            }
        }
        self.script_log.push(format!(
            "тюрьма: гибель игрока {player} — квест заново, срок {days}, штраф {fine}"
        ));
        self.prison_quest_forced(player, sid, planet, Some(days));
    }

    /// Залог за севшего игрока `prisoner`: квест снят, флаг снят, выход как после срока, но без счёта
    /// отсидок; деньги — не выше предела квеста.
    pub(crate) fn prison_bail_free(&mut self, prisoner: PlayerId) {
        let Some(run) = self.prison_runs.remove(&prisoner) else {
            return;
        };
        if let Some(s) = self.ships.get_mut(&run.ship) {
            run.money_limit(&mut s.ai.money);
        }
        self.prison_release(run.owner, run.ship, run.planet, false);
        self.quest_pass(run.ship, run.planet);
        self.script_log
            .push(format!("тюрьма: залог за игрока {prisoner} — на свободе"));
    }
}
