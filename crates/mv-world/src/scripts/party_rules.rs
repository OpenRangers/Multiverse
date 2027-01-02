//! Правила партии поверх модов: где задумка мода для одного игрока спорит с правилами партии. Код модов
//! не меняется — мир ведёт себя иначе только там, где названо здесь.
//!
//! - **Наёмники `ShuMercs` на охоте.** Состояние `MercHunting` каждые сутки ставит цели врага и погоню заново и ни
//!   мира, ни гибели цели не видит. Наёмник, взявший деньги за мир, бросает именно эту охоту; погибший игрок партии
//!   возвращается, и охоты за ним кончаются.
//! - **Шлюпка `ExpTC`.** Смертельный удар мод сам превращает в пересадку на корпус в 30 т, а прежний корабль бросает. В
//!   партии «без штрафа» корабль и так цел после гибели — шлюпка не срабатывает.
//! - **Мостик `ExpPilotBridge`.** Запись есть у каждого игрока, а её код на шаге отсчитывает общие сроки мода — идёт он
//!   один раз, за хозяина.
//!
//! - **Гость для модов — как хозяин.** Моды отличают игрока от NPC по `Player()` и по привязке к скриптам: корабль хозяина
//!   стоит в группах их запусков, корабль гостя — нет, и моды снаряжали его как новорождённого рейнджера. `ExpExplorers`
//!   сделал гостя исследователем: сам повёл в чёрную дыру и запер приказы.
//!
//! Отдельно — [`repair`]: ошибки самих модов. Файлы модов не трогаются.

use super::events::{ON_ENTERING_FORM, ON_LEAVING_FORM, ON_RE_ENTERING_FORM, ON_STEP};
use crate::death_rule::Penalty;
use crate::model::*;

const MERCS: &str = "Script.Mod_ShuMercs";
const LIFEBOAT: &str = "LifeboatLaunchInfo";
const EXPLORER: &str = "ExpExplorers_ExplorerInfo";

/// Программа NPC мода `ExpProgramsNPC`: сведения `Program<имя>NPC`.
fn is_npc_program(kind: &str) -> bool {
    kind.starts_with("Program") && kind.ends_with("NPC")
}

/// Исправить в прочитанном скрипте `name` известную ошибку мода; код другой версии мода остаётся как есть.
///
/// `ShuMercs`, обучение наёмника: занятия прибавляются навыку номер `rand`, а этой переменной мод нигде
/// не даёт значения, — учили всегда меткости. Выбранный навык приходит ответом на вопрос «какой», его и запоминаем.
pub(super) fn repair(name: &str, f: &mut mv_script::file::ScrFile) {
    if name != MERCS {
        return;
    }
    // В диалоге доступны функции из начального кода. Учитываем только те,
    // которые диалог вызывает. Незнакомый синтаксис оставляем автору мода.
    let Ok(init) = mv_script::lang::compile(&f.init) else {
        return;
    };
    let sets = |c: &str| match mv_script::lang::compile(c) {
        Ok(code) => crate::talk::view::touches(&code, &init)
            .written
            .contains("rand"),
        Err(_) => true,
    };
    let d = &mut f.dialogs;
    let trains = |d: &mv_script::file::ScrDialog| {
        d.name == "TrainMBAct" && d.code.contains("ShipSkill(cur_ship, rand,")
    };
    if d.iter().any(trains)
        && !d.iter().any(|d| sets(&d.code))
        && let Some(pick) = d.iter_mut().find(|d| d.name == "TrainMBChoose")
    {
        pick.code.insert_str(0, "rand = GAnswerData;\n");
    }
}

impl World {
    /// Наёмник `merc` (`None` — каждый) бросает охоту на игрока `target`: как сам мод, когда охота кончилась.
    pub(crate) fn end_hunt(&mut self, merc: Option<ShipId>, target: ShipId) {
        let Some(code) = self.script_code.get(MERCS) else {
            return;
        };
        let state = |name: &str| {
            let k = code.file.states.iter().position(|s| s.name == name)?;
            i32::try_from(k).ok()
        };
        let (Some(hunt), Some(calm)) = (state("MercHunting"), state("MercNormal")) else {
            return;
        };
        let Some(rec) = (self.ai.scripts.scripts.iter_mut()).find(|r| r.file == MERCS) else {
            return;
        };
        let mut done = Vec::new();
        for s in (rec.ships.iter_mut()).filter(|s| merc.is_none_or(|m| m == s.ship)) {
            if s.state == hunt && s.data[1] == target {
                (s.data[0], s.data[1], s.state) = (0, 0, calm);
                done.push(s.ship);
            }
        }
        for id in done {
            for b in (self.ai.script_ships.iter_mut()).filter(|b| b.ship == id && b.script == MERCS)
            {
                b.state = calm;
            }
            if let Some(s) = self.ships.get_mut(&id) {
                if s.ai.enemy == target {
                    s.ai.enemy = 0;
                }
                s.ai.script_absolute = 0;
                if s.order.kind == crate::OrderKind::Follow && s.order.obj == target {
                    s.order = Order::none();
                }
            }
        }
    }

    /// Корабль хозяина партии, если `ship` — корабль другого её игрока.
    pub(crate) fn party_guest(&self, ship: ShipId) -> Option<ShipId> {
        let host = super::default_script_player(self)?;
        let s = self.ships.get(&ship)?;
        (ship != host && (s.player.is_some() || s.human)).then_some(host)
    }

    /// Гость, которого моды до этой правки приняли за NPC: отметка исследователя `ExpExplorers` и замок,
    /// поставленный ею на приказы, программы NPC `ExpProgramsNPC`. Импланты остаются: их прибавки уже у корабля.
    pub(crate) fn unmark_guests(&mut self) {
        let programs = |k: &str| k == "ShipWithProgramsInfo" || is_npc_program(k);
        let guests: Vec<ShipId> = (self.ships.values())
            .map(|s| s.id)
            .filter(|&id| self.party_guest(id).is_some())
            .collect();
        for id in guests {
            let Some(s) = self.ships.get_mut(&id) else {
                continue;
            };
            let explorer = (s.ai.infos.iter()).any(|i| i.kind == EXPLORER);
            s.ai.infos
                .retain(|i| i.kind != EXPLORER && !programs(&i.kind));
            if explorer && s.ai.script_absolute != 0 {
                s.ai.script_absolute = 0;
                if !s.hyper {
                    s.order.clear();
                    s.ai.absolute = false;
                }
            }
        }
    }

    /// Исследователи `ExpExplorers`, застрявшие в гипере: в сутки ухода в дыру код мода видел их ещё в
    /// космосе и ставил приказ «лететь», а с ним из гипера не выходят никогда. Они приходят назавтра, как после прыжка, и
    /// свободны: дыры давно нет, и замка мод уже не снимет. Прочих в гипере без прыжка не трогаем — там корабль может
    /// держать сам мод (`Neurolink`).
    pub(crate) fn free_stuck_explorers(&mut self) {
        for s in self.ships.values_mut() {
            if !s.hyper || s.order.kind != crate::OrderKind::Fly {
                continue;
            }
            let Some(mark) = s.ai.infos.iter_mut().find(|i| i.kind == EXPLORER) else {
                continue;
            };
            (mark.data[0], mark.data[1]) = (0, 0);
            s.ai.script_absolute = 0;
            s.order = Order {
                kind: crate::OrderKind::Jump,
                state: 1,
                obj: s.star,
                x: 0.0,
                y: 0.0,
            };
        }
    }

    /// Молчат ли сведения `kind` корабля `ship` на событии `ev`: шлюпка игрока в партии «без штрафа», шаг мостика гостя.
    pub(crate) fn party_mutes(&self, ship: ShipId, kind: &str, ev: u8) -> bool {
        if kind == super::own::BRIDGE_INFO && ev == ON_STEP {
            return super::default_script_player(self).is_some_and(|host| host != ship);
        }
        kind == LIFEBOAT
            && ![ON_ENTERING_FORM, ON_LEAVING_FORM, ON_RE_ENTERING_FORM].contains(&ev)
            && self.death_rule.penalty == Penalty::Respawn
            && self.players.len() + self.player_ships_free.len() > 1
            && self.players.values().any(|p| p.ship == ship)
    }
}
