use crate::ai::view::OWNER_PIRATES;
use crate::model::*;
use crate::scripts::var;
use mv_script::state::ScriptRec;

const CHAPTERS: usize = 8;
const LAST: usize = 7;
const TASKS: &str = "PC_pla";

/// Общие переменные глав: счёт двойного агента, посещённые звёзды, остаток наград, враг главы 5, задания правителей. У
/// каждого, кто ведёт сюжет сам, — свои (`scripts/own.rs`).
pub(crate) const STORY_VARS: [&str; 15] = [
    "agent_counter",
    "visited_locations",
    "pirate_mod",
    "gov_mod",
    "reward_eq_size",
    "shu_race",
    "shu_face",
    "shu_name",
    "shu_extra_mission",
    "khan_counter",
    "array_script_names",
    "array_quest_statuses",
    "array_chosen_planets",
    "request_dialog",
    "shu_center_destroyed",
];

fn short(file: &str) -> &str {
    file.strip_prefix("Script.").unwrap_or(file)
}

/// Номер главы файла или шаблона: 0 — вербовка.
pub(crate) fn chapter(file: &str) -> Option<usize> {
    let n = short(file).strip_prefix("PC_part")?.parse().ok()?;
    (n < CHAPTERS).then_some(n)
}

/// Глава сюжета или задание правителя, но не вербовка.
fn story(file: &str) -> bool {
    chapter(file).is_some_and(|n| n > 0) || short(file).starts_with(TASKS)
}

/// Задание главы уже взято.
fn begun(r: &ScriptRec) -> bool {
    var(&r.init_vars, "quest_started").is_some_and(|v| v.as_i64() != 0)
}

impl World {
    /// Переход на сторону пиратов: `true` — каждый решает за себя, иначе — вся партия.
    pub fn set_private_clan_side(&mut self, private: bool) {
        self.private_clan_side = private;
    }

    /// Прогресс сюжета клана: `true` — у каждого свой.
    pub fn set_private_clan_story(&mut self, private: bool) {
        self.private_clan_story = private;
    }

    /// Игрок скриптов партии. Не [`crate::scripts::default_script_player`]: пока новичок входит, он там на время первый.
    pub(crate) fn story_host(&self) -> Option<ShipId> {
        let mut ships = self.players.values().map(|p| p.ship);
        let local = self.local_ship.filter(|&l| ships.clone().any(|s| s == l));
        local.or_else(|| ships.next())
    }

    /// Гость ли игрок корабля `sid`.
    pub(crate) fn story_guest(&self, sid: ShipId) -> bool {
        self.story_host().is_some_and(|h| h != sid)
    }

    fn in_clan(&self, sid: ShipId) -> bool {
        (self.ships.get(&sid)).is_some_and(|s| s.ai.true_clan || s.owner == OWNER_PIRATES)
    }

    /// Есть ли у игрока корабля `sid` скрипты, которые идут только за него.
    pub(crate) fn owns_scripts(&self, sid: ShipId) -> bool {
        (self.ai.scripts.scripts.iter()).any(|r| r.owner == sid)
    }

    /// За кого идёт скрипт номер `i`; 0 — общий.
    pub(crate) fn script_owner(&self, i: usize) -> ShipId {
        self.ai.scripts.scripts.get(i).map_or(0, |r| r.owner)
    }

    /// Чьим будет запуск `name`, который просит код скрипта `script`: задания главы — её хозяина, вербовка из предыстории
    /// гостя (`EvoNewBeginnings`) — самого гостя; 0 — общий.
    pub(crate) fn run_owner(&self, script: usize, name: &str) -> ShipId {
        match self.script_owner(script) {
            0 if chapter(name).is_some() => crate::scripts::script_player(self)
                .filter(|&s| self.story_guest(s))
                .unwrap_or(0),
            owner => owner,
        }
    }

    /// Молчит ли скрипт номер `i`: глава или задание того, кто сейчас сюжет не ведёт, и последняя глава, пока развязка —
    /// у другого или уже была.
    pub(crate) fn story_silent(&self, i: usize) -> bool {
        let list = &self.ai.scripts.scripts;
        let Some(r) = list.get(i).filter(|r| story(&r.file)) else {
            return false;
        };
        let Some(host) = self.story_host().filter(|_| self.players.len() > 1) else {
            return false;
        };
        let teller = |r: &ScriptRec| if r.owner == 0 { host } else { r.owner };
        if !self.private_clan_story && self.clan_leader != 0 && self.clan_leader != teller(r) {
            return true;
        }
        if chapter(&r.file) != Some(LAST) || begun(r) {
            return false;
        }
        let won = self.ai.boss_turns.get(12).copied().unwrap_or(0);
        (1..=3).contains(&won)
            || (list.iter())
                .any(|x| chapter(&x.file) == Some(LAST) && teller(x) != teller(r) && begun(x))
    }

    /// Ведёт ли скрипт номер `i` разговор с игроком корабля `me`: свой — да, чужой — нет, общий — с игроком скриптов, а
    /// с гостем (`guest`) — только мода.
    pub(crate) fn script_heard(&self, i: usize, me: ShipId, guest: bool) -> bool {
        let Some(r) = self.ai.scripts.scripts.get(i) else {
            return false;
        };
        let speaks = match r.owner {
            0 => !guest || self.script_from_mod(i),
            owner => owner == me,
        };
        speaks && !self.story_silent(i)
    }

    /// Уходит ли запись `r` в сохранение обычной игры игрока корабля `me`: у кого свой сюжет — его главы вместо общих.
    pub fn script_exported(&self, r: &ScriptRec, me: ShipId) -> bool {
        let common = !story(&r.file) && chapter(&r.file).is_none();
        r.owner == me || r.owner == 0 && (common || !self.owns_scripts(me))
    }

    /// Сюжет клана перед сутками и перед разговором на станции: кто ведёт главы, каких запусков не хватает, звание и очки.
    pub(crate) fn clan_story(&mut self) {
        let mut people: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        if people.len() < 2 || !self.ai.scripts_on {
            return;
        }
        let Some(host) = self.story_host() else {
            return;
        };
        self.story_adopt(host, &people);
        people.retain(|id| self.ships.contains_key(id));
        if self.private_clan_story {
            self.clan_leader = 0;
        } else {
            // Кто вернулся к Коалиции, ведёт сюжет, только если пиратов в партии не осталось: его звание другим не идёт.
            let now = |id: &ShipId| self.ships[id].owner == OWNER_PIRATES;
            let pirates: Vec<ShipId> = if people.iter().any(now) {
                people.iter().copied().filter(now).collect()
            } else {
                (people.iter().copied())
                    .filter(|&id| self.in_clan(id))
                    .collect()
            };
            if !pirates.contains(&self.clan_leader) {
                self.clan_leader = self.best_pirate(&pirates);
            }
        }
        for id in people.into_iter().filter(|&id| id != host) {
            self.story_start(id);
        }
        self.party_clan_progress();
    }

    /// Кому вести общий сюжет: у кого идёт развязка, затем у кого выше звание и очки, при равных — игрок скриптов и
    /// первый по порядку. Пиратов в партии нет — 0.
    fn best_pirate(&self, pirates: &[ShipId]) -> ShipId {
        let host = self.story_host();
        let list = &self.ai.scripts.scripts;
        let storms = |id: ShipId| {
            (list.iter()).any(|r| {
                let teller = if r.owner == 0 { host } else { Some(r.owner) };
                chapter(&r.file) == Some(LAST) && teller == Some(id) && begun(r)
            })
        };
        (pirates.iter().enumerate())
            .max_by_key(|&(k, &id)| {
                let a = &self.ships[&id].ai;
                let first = (Some(id) == host, std::cmp::Reverse(k));
                (storms(id), a.pirate_rank, a.pirate_points, first)
            })
            .map_or(0, |(_, &id)| id)
    }

    fn story_adopt(&mut self, host: ShipId, people: &[ShipId]) {
        let mut i = 0;
        while let Some(r) = self.ai.scripts.scripts.get(i) {
            let (file, owner) = (r.file.clone(), r.owner);
            if owner != 0 && !people.contains(&owner) {
                self.script_release(i);
                continue;
            }
            let bound = |id: ShipId| r.ships.iter().any(|s| s.ship == id);
            if owner == 0
                && chapter(&file).is_some()
                && !bound(host)
                && let Some(&guest) = people.iter().find(|&&id| bound(id))
            {
                let twin = |x: &ScriptRec| x.owner == guest && x.file == file;
                if self.ai.scripts.scripts.iter().any(twin) {
                    self.script_release(i);
                    continue;
                }
                self.ai.scripts.scripts[i].owner = guest;
                for t in &mut self.ai.scripts.templates {
                    if t.active == i as i32 {
                        t.active = -1;
                    }
                }
            }
            i += 1;
        }
    }

    /// Недостающие запуски гостя `id`: вербовка тому, кто не в клане, главы — тому, кто ведёт сюжет. Условие запуска —
    /// самой игры: общий код файла от имени этого игрока вызвал `GRun()`.
    fn story_start(&mut self, id: ShipId) {
        let pirate = self.in_clan(id);
        let tells = pirate && (self.private_clan_story || self.clan_leader == id);
        // Списки наград и звёзд готовит начальный код вербовки: кто вступил без неё, тому она нужна ради него. Дальше её
        // снимает собственный код дня.
        let blank = !self.story_vars_ready(id);
        for n in 0..CHAPTERS {
            let wanted = if n == 0 {
                !pirate || tells && blank
            } else {
                tells
            };
            if wanted {
                self.story_launch(id, n, n == 0 && pirate);
            }
        }
    }

    fn story_launch(&mut self, id: ShipId, n: usize, force: bool) {
        let name = format!("PC_part{n}");
        let (_, file) = self.script_binding(&name);
        let runs = |r: &ScriptRec| r.owner == id && r.file == file;
        if self.ai.scripts.scripts.iter().any(runs) {
            return;
        }
        let (Some(c), Some(star)) = (
            self.script_code.get(&file).cloned(),
            self.ships.get(&id).map(|s| s.star),
        ) else {
            return;
        };
        let Ok(code) = mv_script::lang::compile(&c.file.global_code) else {
            return;
        };
        let old = self.script_speaker.replace(id);
        let mut locals = vec![mv_script::Var {
            name: "GScriptName".into(),
            value: mv_script::Value::Str(name.clone()),
        }];
        // Мод, который сюжет отключил (`BlockPirates`), `GRun` не зовёт вовсе.
        let go =
            self.run_loose(&code, &mut locals).0 || force && c.file.global_code.contains("GRun");
        if go && !self.script_run_for(star, 0, &name, id, false) {
            self.script_log
                .push(format!("{name}: не запустился для корабля {id}"));
        }
        self.script_speaker = old;
    }
}
