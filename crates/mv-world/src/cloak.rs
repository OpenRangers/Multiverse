//! Маскировка игрока в бою: две проверки
//! «действует ли» и раскрытие серии доминатора.
//!
//! - «Действует на не-доминатора» (`on_ordinary`): маскировка включена, корабль не игрок, не пират, не напарник
//!   игрока, не из группы `GroupFem` скрипта `PC_fem_rangers`. Тяг нет.
//! - «Действует на доминатора серии `с`» (`on_dominator`): корабль-игрок, у доминатора нет своей фракции скрипта,
//!   игрок в обычном космосе. При логике 0 нужна маскировка той же серии, иначе серия раскрывается.
//!   При логике 1 маскировка действует до раскрытия, при логике ≥ 2 — и после. Раскрытие применяет вызывающий
//!   (`World::reveal_series`) — у решений и боя мир только для чтения.
//! - Раскрытие (`World::reveal_series`): серия ещё не раскрыта — раскрыта; на игроке маскировка этой серии — пузырь
//!   вида 0 `ShipInfo.AddInfo.Chameleon.Detect`. Сброс всех трёх — при приходе игрока в звезду (`sim.rs`).
//!
//! - Событие 17 `OnChameleonConfusion`: маскировка включена и корабль не игрок — К игрока
//!   (объект 1 — корабль, параметр — ответ без скриптов), затем К корабля (параметр — итог игрока); итог ≠ 0 —
//!   действует. Проверка читается в мире только для чтения (решения, фразы), поэтому события шлются заранее, в
//!   изменяемом мире: по всем парам звезды до её решений и по паре разговора до приветствия
//!   ([`World::chameleon_events`]); ответ хранится до следующего расчёта.
//!
//! Скрипт `PlayerLogicChameleon` задаёт логику трёх серий отдельно для корабля игрока.

use crate::ai::view::LABEL_PIRATE;
use crate::combat::{dominator, series_of};
use crate::model::*;
use crate::targets::in_space;

/// Раскрытие серии `с` у игрока: (корабль игрока, серия).
pub(crate) type Reveal = (ShipId, u8);

/// Серия раскрыта у игрока `p` — по его записи или по ещё не применённым раскрытиям `pending`.
fn revealed(p: &Ship, c: u8, pending: &[Reveal]) -> bool {
    p.ai.chameleon_revealed
        .get(usize::from(c))
        .copied()
        .unwrap_or(true)
        || pending.contains(&(p.id, c))
}

/// Корабль в группе `GroupFem` скрипта `PC_fem_rangers`.
fn fem_ranger(w: &World, s: &Ship) -> bool {
    w.ai.scripts.scripts.iter().any(|r| {
        r.file == "Script.PC_fem_rangers"
            && r.ships.iter().any(|x| {
                x.ship == s.id
                    && w.script_code
                        .get(&r.file)
                        .and_then(|c| c.file.groups.get(usize::try_from(x.group).ok()?))
                        .is_some_and(|g| g.name == "GroupFem")
            })
    })
}

/// «Действует на не-доминатора»: у игрока `p` включена маскировка, `s` — не игрок, не пират, не напарник `p`, не
/// из группы `GroupFem` скрипта `PC_fem_rangers`.
pub(crate) fn on_ordinary(w: &World, p: &Ship, s: &Ship) -> bool {
    if let Some(&said) = w.chameleon_said.get(&(p.id, s.id))
        && p.look.chameleon
        && !w.is_player_ship(s)
    {
        return said;
    }
    on_ordinary_plain(w, p, s)
}

/// Корабль `k` не может открыть разговор с игроком `p`: маскировка игрока на него действует. Право
/// окликнуть и под маскировкой — у привязанного к скрипту под его управлением ([`World::script_led`]).
pub(crate) fn hides_from_talk(w: &World, p: &Ship, k: &Ship) -> bool {
    on_ordinary(w, p, k) && !w.script_led(k)
}

/// Ответ «действует на не-доминатора» без событий скриптов.
fn on_ordinary_plain(w: &World, p: &Ship, s: &Ship) -> bool {
    p.look.chameleon
        && w.is_player_ship(p)
        && !w.is_player_ship(s)
        && !s.human
        && s.look.label != LABEL_PIRATE
        && s.ai.partner != p.id
        && !fem_ranger(w, s)
}

/// «Действует на доминатора» `d`: ответ и серия к раскрытию. Не доминатор, `p` не игрок, у `d` своя фракция
/// скрипта, `p` не в обычном космосе или серия уже раскрыта (в записи или в `pending`) — «нет» без раскрытия; маскировка
/// выключена или другой серии — «нет» и раскрыть серию `d`; иначе «да».
pub(crate) fn on_dominator(
    w: &World,
    p: &Ship,
    d: &Ship,
    pending: &[Reveal],
) -> (bool, Option<Reveal>) {
    let Some(c) = series_of(d).filter(|c| *c < 3) else {
        return (false, None);
    };
    let logic = p.ai.chameleon_logic[usize::from(c)];
    if !w.is_player_ship(p)
        || w.own_script_faction(d.id)
        || !in_space(p)
        || (logic < 2 && revealed(p, c, pending))
    {
        return (false, None);
    }
    if logic == 0 && (!p.look.chameleon || p.look.chameleon_series != c) {
        (false, Some((p.id, c)))
    } else {
        (true, None)
    }
}

/// Пара «стрелок — кандидат» исключена маскировкой: стрелок — доминатор и маскировка кандидата-игрока
/// на него действует, или кандидат — доминатор и маскировка стрелка-игрока на него действует. Раскрытие проверки
/// дописывается в `pending`.
pub(crate) fn pair_cloaked(w: &World, a: &Ship, b: &Ship, pending: &mut Vec<Reveal>) -> bool {
    let (p, d) = if dominator(a) {
        (b, a)
    } else if dominator(b) {
        (a, b)
    } else {
        return false;
    };
    let (yes, rev) = on_dominator(w, p, d, pending);
    pending.extend(rev);
    yes
}

impl World {
    /// Событие 17 по парам «игрок с маскировкой — корабль» звезды `star` (`only` — одна пара разговора): ответ
    /// запоминается для [`on_ordinary`]. Без кодов действий — ничего.
    pub(crate) fn chameleon_events(&mut self, star: StarId, only: Option<(ShipId, ShipId)>) {
        if !self.act_ready() {
            return;
        }
        let mut pairs: Vec<(ShipId, ShipId)> = match only {
            Some(pair) => vec![pair],
            None => {
                let mut here: Vec<&Ship> = self.ships.in_star(star).collect();
                here.sort_by_key(|s| s.list_pos);
                let players: Vec<ShipId> = here
                    .iter()
                    .filter(|p| p.look.chameleon && self.is_player_ship(p))
                    .map(|p| p.id)
                    .collect();
                players
                    .iter()
                    .flat_map(|&p| {
                        here.iter()
                            .filter(|s| !self.is_player_ship(s))
                            .map(move |s| (p, s.id))
                    })
                    .collect()
            }
        };
        pairs.retain(|(p, s)| {
            p != s
                && self.ships.get(p).is_some_and(|x| x.look.chameleon)
                && self.ships.get(s).is_some_and(|x| !self.is_player_ship(x))
        });
        for (p, s) in pairs {
            let (Some(pp), Some(ss)) = (self.ships.get(&p), self.ships.get(&s)) else {
                continue;
            };
            let plain = i32::from(on_ordinary_plain(self, pp, ss));
            let none = mv_script::Value::Dword(0);
            let ship = mv_script::Value::Dword(crate::scripts::REF_SHIP | s);
            let ev = crate::scripts::events::ON_CHAMELEON_CONFUSION;
            let r = self.ship_event(p, ev, ship, none.clone(), plain);
            let r = self.ship_event(s, ev, none.clone(), none, r);
            self.chameleon_said.insert((p, s), r != 0);
        }
    }

    /// Раскрытие серии `c` у игрока `p`: ещё не раскрыта — раскрыта; на игроке маскировка этой серии —
    /// пузырь вида 0 `ShipInfo.AddInfo.Chameleon.Detect`.
    pub(crate) fn reveal_series(&mut self, p: ShipId, c: u8) {
        let Some(s) = self.ships.get_mut(&p) else {
            return;
        };
        let Some(r) = s.ai.chameleon_revealed.get_mut(usize::from(c)) else {
            return;
        };
        if *r {
            return;
        }
        *r = true;
        if s.look.chameleon && s.look.chameleon_series == c {
            let series = self.lines(&format!(
                "ShipType.Dominator.{}.0",
                crate::talk::chameleon::SERIES[usize::from(c)]
            ));
            let t = self
                .lines("ShipInfo.AddInfo.Chameleon.Detect")
                .replace("<Series>", &series);
            self.upsert_message(p, "", 0, self.day as i32, t);
        }
    }

    /// Раскрытие доминатором `d` у игрока `p` по поводу:
    /// у `d` нет своей фракции скрипта, игрок в той же звезде.
    pub(crate) fn reveal_by(&mut self, p: ShipId, d: ShipId) {
        let (Some(ps), Some(ds)) = (self.ships.get(&p), self.ships.get(&d)) else {
            return;
        };
        let Some(c) = series_of(ds).filter(|c| *c < 3) else {
            return;
        };
        if !self.is_player_ship(ps) || ps.star != ds.star || self.own_script_faction(d) {
            return;
        }
        self.reveal_series(p, c);
    }

    /// Развёртывание игроком своего транклюкатора при включённой маскировке: раскрываются серии всех
    /// доминаторов звезды без своей фракции.
    pub(crate) fn reveal_on_drone(&mut self, p: ShipId) {
        let Some(ps) = self.ships.get(&p) else {
            return;
        };
        if !ps.look.chameleon {
            return;
        }
        let star = ps.star;
        let doms: Vec<ShipId> = crate::ai::view::View::new(self)
            .ships_in(star)
            .iter()
            .copied()
            .filter(|id| self.ships.get(id).is_some_and(dominator))
            .collect();
        for d in doms {
            self.reveal_by(p, d);
        }
    }
}
