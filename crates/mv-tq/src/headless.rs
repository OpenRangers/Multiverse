use crate::qmm::Quest;
use crate::rng::{TqRng, ZeroRng};
use crate::run::{Action, Game};

/// Предел шагов.
pub const STEPS: u32 = 3000;

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    /// «победа», «провал», «смерть», «предел», «тупик», «только серые», «нет старта».
    pub result: &'static str,
    /// Шаги — вызовы «вход в локацию» и «проход перехода», в том числе давшие только «далее» и вложенные.
    pub steps: u32,
    pub days: i64,
    pub draws: u64,
    /// Значения всех `P + 1` параметров через запятую.
    pub params: String,
}

/// Прогнать квест.
pub fn run(q: &std::sync::Arc<Quest>) -> Summary {
    run_traced(q, false).0
}

/// Прогнать квест с остановками на «прошло дней» ([`Game::pause_days`]) и продолжением сразу (суток мира нет): итог
/// обязан совпасть с [`run`].
pub fn run_paused(q: &std::sync::Arc<Quest>) -> Summary {
    run_inner(q, false, true).0
}

/// Прогнать квест со следом вызовов: шаг, вызов (`L<id>` / `T<id>`), тяги до и после.
pub fn run_traced(q: &std::sync::Arc<Quest>, trace: bool) -> (Summary, Vec<(String, u64, u64)>) {
    run_inner(q, trace, false)
}

fn run_inner(
    q: &std::sync::Arc<Quest>,
    trace: bool,
    pause: bool,
) -> (Summary, Vec<(String, u64, u64)>) {
    let mut rng = ZeroRng::default();
    let started = Game::start_inner(
        std::sync::Arc::clone(q),
        1000,
        STEPS,
        &mut rng,
        &|_| None,
        trace,
        pause,
        &[],
    );
    let Some(mut g) = started else {
        let s = Summary {
            result: "нет старта",
            steps: 0,
            days: 0,
            draws: rng.draws(),
            params: String::new(),
        };
        return (s, Vec::new());
    };
    let mut days = 0i64;
    let result = loop {
        let mut acts = g.take();
        while g.is_paused() {
            g.resume(&mut rng);
            acts.extend(g.take());
        }
        days += acts
            .iter()
            .map(|a| match a {
                Action::Days(d) if *d > 0 => i64::from(*d),
                _ => 0,
            })
            .sum::<i64>();
        if g.calls >= STEPS {
            break "предел";
        }
        if let Some(r) = acts.iter().find_map(|a| match a {
            Action::Win => Some("победа"),
            Action::Fail => Some("провал"),
            Action::Death => Some("смерть"),
            _ => None,
        }) {
            break r;
        }
        if g.stuck {
            break "тупик";
        }
        if acts.contains(&Action::NextOutcome) {
            g.outcome(&mut rng);
            continue;
        }
        if let Some(&id) = acts.iter().find_map(|a| match a {
            Action::NextLocation(id) => Some(id),
            _ => None,
        }) {
            g.enter(id, &mut rng);
            continue;
        }
        if let Some(&id) = acts.iter().find_map(|a| match a {
            Action::NextTransition(id) => Some(id),
            _ => None,
        }) {
            g.pass(id, &mut rng);
            continue;
        }
        let choices: Vec<i32> = acts
            .iter()
            .filter_map(|a| match a {
                Action::Choice { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        let passes = |id: i32| {
            q.transitions
                .iter()
                .position(|t| t.id == id)
                .map_or(0, |i| g.passes[i])
        };
        let Some(&pick) = choices.iter().min_by_key(|&&id| passes(id)) else {
            let gray = acts.iter().any(|a| matches!(a, Action::Gray { .. }));
            break if gray {
                "только серые"
            } else {
                "тупик"
            };
        };
        g.pass(pick, &mut rng);
    };
    let params: Vec<String> = g.values.iter().map(|v| v.to_string()).collect();
    let s = Summary {
        result,
        steps: g.calls.min(STEPS),
        days,
        draws: rng.draws(),
        params: params.join(","),
    };
    (s, g.trace.take().unwrap_or_default())
}
