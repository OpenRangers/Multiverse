//! Автосейв мира перед действием игрока.
//!
//! Мир файлов не пишет: перед действием из списка он снимает свою копию ([`Autosave::ready`]), файл из неё делает
//! сервер. Копия — ровно «до действия»: проверки действия уже прошли, сам мир ещё не менялся. Без сервера
//! ([`Autosave::on`] снят) копий нет.
//!
//! Место боя правительства — у сервера: бой начинает он (`Party::launch_robot`).

use crate::arcade::ArcadeCall;
use crate::model::*;
use crate::robots::{RobotCall, RobotEntry};
use std::sync::Arc;

/// Заявки боёв, которые сервер уже забрал из мира, а итога ещё нет: в копиях мира для сохранений они возвращаются в
/// очередь ([`World::save_copy`]), иначе после загрузки боя нет, а скрипт ждёт его итога вечно.
#[derive(Clone, Debug, Default)]
pub struct Battles {
    pub robot: Vec<RobotCall>,
    pub arcade: Vec<ArcadeCall>,
    /// Трюмы и корпуса, которые уже изменил идущий бой аркады — первый в `arcade`.
    pub holds: Option<ArenaHolds>,
}

/// Что участники боя аркады подобрали и выбросили и чей корпус бой уже записал в мир. Бой начнётся заново со всеми кучами узла, поэтому в
/// копии мира подобранного в трюмах нет, выброшенное, что лежит на арене, — снова у хозяев, а корпус — каким был до боя.
#[derive(Clone, Debug, Default)]
pub struct ArenaHolds {
    pub taken: Vec<(ShipId, crate::GearItem)>,
    pub thrown: Vec<(ShipId, crate::GearItem)>,
    /// Корабль, номер корпуса и его прочность до того, как экран корабля записал в мир прочность из боя
    /// ([`World::arcade_ship_screen`]).
    pub hulls: Vec<(ShipId, u32, i32)>,
}

impl Battles {
    pub fn is_empty(&self) -> bool {
        self.robot.is_empty() && self.arcade.is_empty()
    }

    /// Забрать заявки корабля `ship`.
    pub fn take_of(&mut self, ship: ShipId) -> Battles {
        Battles {
            robot: self.robot.extract_if(.., |c| c.owner == ship).collect(),
            arcade: self.arcade.extract_if(.., |c| c.owner == ship).collect(),
            holds: None,
        }
    }
}

/// Заявка автосейва: чьё действие и мир до него.
#[derive(Clone, Debug)]
pub struct AutosaveCopy {
    pub player: PlayerId,
    pub world: Arc<World>,
    /// Взлёт кнопкой ангара: в партии такой автосейв — не чаще раза в сутки.
    pub takeoff: bool,
    /// Порядок копии среди снимков партии ([`Autosave::next_mark`]).
    pub mark: u64,
}

/// Автосейв мира (в слепок не пишется).
#[derive(Clone, Debug, Default)]
pub struct Autosave {
    /// Копии нужны (включает сервер с папкой сохранений).
    pub on: bool,
    /// Сутки, автосейв взлёта которых уже записан: другие взлёты этих суток копии не снимают.
    pub takeoff_day: Option<u32>,
    /// Копия, которую ещё не забрал сервер. Второе действие той же команды заменяет первую.
    pub ready: Option<AutosaveCopy>,
    /// Счётчик снимков мира: копии автосейва и снимки сохранений сервера.
    pub marks: u64,
    /// Идущие бои партии — говорит сервер перед всем, что может снять копию.
    pub battles: Battles,
    /// Идёт конец суток, разбираются заявки скриптов: копия доводится до конца этих суток.
    pub(crate) day_end: bool,
}

impl Autosave {
    /// Отметка нового снимка мира: у более позднего она больше (копия автосейва может ждать записи дольше суток).
    pub fn next_mark(&mut self) -> u64 {
        self.marks += 1;
        self.marks
    }
}

impl World {
    /// Снять копию мира перед действием игрока `player`. `true` — копия снята, и код `BV.OnSave` скриптов уже исполнен. Перед боем правительства зовёт сервер.
    pub fn autosave_before(&mut self, player: PlayerId, takeoff: bool) -> bool {
        if !self.autosave.on || (takeoff && self.autosave.takeoff_day == Some(self.day)) {
            return false;
        }
        let mut copy = self.save_copy();
        // Копия — ещё и точка отката партии: в ней нет ни идущей команды с её окнами, ни вложенной копии.
        copy.autosave = Autosave::default();
        copy.modal = copy.modal.idle();
        if self.autosave.day_end {
            // Разговоры `Dialog` этих суток в мире откроются после заявок — в копии сразу: иначе после загрузки их нет.
            copy.held_dialogs.clear();
            copy.open_script_dialogs();
            copy.hail_talks_open();
            copy.day_tail();
            // Записи для плёнки этих суток: дорожки следующих они не касаются.
            copy.connections.clear();
            copy.script_takes.clear();
            copy.film_fx.clear();
            copy.film_items.clear();
        }
        let mark = self.autosave.next_mark();
        self.autosave.ready = Some(AutosaveCopy {
            player,
            world: Arc::new(copy),
            takeoff,
            mark,
        });
        true
    }

    /// Копия мира для сохранения ([`World::save_world`]) с заявками идущих боёв ([`Autosave::battles`]).
    pub fn save_copy(&mut self) -> World {
        let battles = self.autosave.battles.clone();
        let mut copy = self.save_world().clone();
        copy.battles_back(&battles);
        copy
    }

    /// Заявки идущих боёв — снова в очередь: после загрузки бой начнётся заново. Бой правительства не возвращается, как в
    /// его собственном автосейве: предложение планеты прежнее, взять его можно снова. Заказ боя аркады скриптом стоит в
    /// своей очереди до итога; корабль, который за сутки боя вышел из гипера, в дыру не возвращается.
    pub fn battles_back(&mut self, battles: &Battles) {
        for c in &battles.robot {
            let mut c = c.clone();
            let wanted = match &mut c.entry {
                RobotEntry::Gov { .. } => false,
                RobotEntry::Terron { terron, .. } => {
                    (self.ships.get(&c.owner)).is_some_and(|s| s.docked == Some(*terron))
                }
                RobotEntry::Script { script, mark, .. } => {
                    (*script, *mark) =
                        (self.live_script(*script, *mark), self.removed_scripts.len());
                    *script != usize::MAX
                }
            };
            let mut queued = self.robot_calls.iter().chain(&self.robot_held);
            // В очереди и у отложенных боёв номер скрипта уже сдвинут при удалении.
            // Один игрок может ждать двух разных заказов StartRobots.
            if wanted && !queued.any(|q| q == &c) {
                self.robot_calls.insert(0, c);
            }
        }
        for (i, c) in battles.arcade.iter().enumerate() {
            let hyper = self.ships.get(&c.owner).is_some_and(|s| s.hyper);
            let queued = self.arcade_calls.iter().any(|q| q.owner == c.owner);
            let again = match c.script {
                Some(s) => {
                    let s = self.live_script(s, self.order_mark);
                    self.ai.ab.orders.iter().any(|o| o.script == s)
                }
                None => hyper && !queued,
            };
            if again && c.script.is_none() {
                self.arcade_calls.insert(0, c.clone());
            }
            if let Some(h) = battles.holds.as_ref().filter(|_| again && i == 0) {
                self.arena_undo(h);
            }
        }
    }

    /// Игрок корабля `sid`.
    pub(crate) fn player_of_ship(&self, sid: ShipId) -> Option<PlayerId> {
        self.players
            .iter()
            .find(|(_, p)| p.ship == sid)
            .map(|(&id, _)| id)
    }

    pub fn save_failed(&mut self, player: PlayerId, what: SaveFail) {
        let Some(sid) = self.players.get(&player).map(|p| p.ship) else {
            return;
        };
        let (key, plain) = match what {
            SaveFail::Auto => ("Warning.AutoSaveFailed", "Автосохранение не записано."),
            SaveFail::Quick => ("Warning.QuickSaveFailed", "Быстрое сохранение не записано."),
            SaveFail::Turn => ("Warning.TurnSaveFailed", "Сохранение хода не записано."),
        };
        let text = self
            .card_text(key)
            .or_else(|| self.cfg_lang.get(key).map(str::to_string))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| plain.to_string());
        self.upsert_message(sid, "", 5, self.day as i32, text);
    }
}

/// Вид сохранения без окна, которое не записалось.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveFail {
    Auto,
    Quick,
    Turn,
}
