use super::{Host, REF_MASK, REF_PLANET, REF_SHIP, script_player};
use crate::model::*;
use crate::scripts::DialogBuf;
use mv_script::Value;
use serde::{Deserialize, Serialize};

type Res = Result<Value, String>;

/// Разговор, который ждёт открытия: игрок (его корабль), которому вызов принят, — окно откроется ему; скрипт, реплика его
/// диалога (`None` — `Dialog(корабль)`), корабль (0 — планета).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DialogCall {
    pub me: ShipId,
    pub script: usize,
    pub reply: Option<i32>,
    pub ship: ShipId,
    pub planet: Option<PlanetId>,
    /// Номер диалога (`Dialog(номер, место…)`) и корабль, чей код его звал.
    pub dialog: Option<usize>,
    pub caller: ShipId,
    /// Вызов из расчёта суток.
    pub day: bool,
}

/// Разговор `Dialog`, поставленный расчётом суток и показанный после них. Поменял он переменные скрипта — код, дойдя в
/// следующие сутки до того же вызова с той же репликой, продолжает как после разговора. Не поменял — помнить незачем: код и
/// так шёл бы той же дорогой, и такой же вызов откроет окно снова.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct HeldDialog {
    pub call: DialogCall,
    /// Переменные до разговора, пока он идёт.
    vars: Option<Vec<Value>>,
}

impl Host<'_> {
    /// `Dialog(корабль)`, `Dialog(номер, место…)`: 1 — разговор будет, 0 — нет.
    pub(super) fn dialog_call(&mut self, a: &[Value]) -> Res {
        let no = Ok(Value::Int(0));
        let Some(first) = a.first() else {
            return Err("Error.Script Dialog".into());
        };
        // Проверки до всего: игрок в обычном космосе, на карте системы, без другого разговора.
        let Some(me) = script_player(self.w).filter(|&me| self.w.dialog_free(me)) else {
            return no;
        };
        let call = DialogCall {
            me,
            script: self.script,
            reply: None,
            ship: 0,
            planet: None,
            dialog: None,
            caller: self.cur,
            day: self.w.script_flow.in_day,
        };
        if let Some(k) = Self::obj(first, REF_SHIP) {
            let near = self.w.dialog_target(me, k) && self.w.dialog_near(me, k);
            if near {
                self.w.script_dialogs.push(DialogCall { ship: k, ..call });
            }
            return Ok(Value::Int(i32::from(near)));
        }
        if a.len() < 2 {
            return no;
        }
        let d = usize::try_from(first.as_i64()).ok();
        let code = self
            .rec()
            .and_then(|r| self.w.script_code.get(&r.file))
            .and_then(|c| c.dialogs.get(d?).cloned());
        let (Some(d), Some(code)) = (d, code) else {
            return Err(format!(
                "Error.Script Dialog: нет диалога {}",
                first.as_i64()
            ));
        };
        let call = DialogCall {
            dialog: Some(d),
            ..call
        };
        for v in &a[1..] {
            let places = match v {
                Value::Dword(x) if x & REF_MASK == REF_PLANET => vec![DialogCall {
                    planet: Some(x & !REF_MASK),
                    ..call
                }],
                Value::Dword(x) if x & REF_MASK == REF_SHIP => vec![DialogCall {
                    ship: x & !REF_MASK,
                    ..call
                }],
                v => {
                    let group = v.as_i64() as i32;
                    let ships = self.rec().map_or(&[][..], |r| &r.ships).iter();
                    // Игрока пропускает только обход группы.
                    ships
                        .filter(|s| s.group == group && s.ship != me)
                        .map(|s| DialogCall {
                            ship: s.ship,
                            ..call
                        })
                        .collect()
                }
            };
            for p in places {
                let there = match p.planet {
                    Some(id) => self.w.planets.contains_key(&id),
                    None => self.w.dialog_target(me, p.ship),
                };
                if !there {
                    continue;
                }
                let reply = self.w.dialog_reply(self.script, d, &code, None);
                if reply < 0 {
                    continue;
                }
                let p = DialogCall {
                    reply: Some(reply),
                    ..p
                };
                if let Some(k) = self.w.held_dialogs.iter().position(|h| h.call == p) {
                    self.w.held_dialogs.remove(k);
                    return Ok(Value::Int(1));
                }
                // Реплику код поставил — собеседник найден; далёкому кораблю в сутках отказ, действия кода остаются.
                let near = p.planet.is_some() || self.w.dialog_near(me, p.ship);
                if near {
                    self.w.script_dialogs.push(p);
                }
                return Ok(Value::Int(i32::from(near)));
            }
        }
        no
    }
}

impl World {
    fn dialog_player(&self, me: ShipId) -> Option<PlayerId> {
        self.players
            .iter()
            .find(|(_, p)| p.ship == me)
            .map(|(id, _)| *id)
    }

    /// Игроку корабля `me` можно открыть разговор: он в обычном космосе — не
    /// на планете, не у станции, не в гипере. Проверяется в миг вызова; у принятой заявки снова смотрится только гипер.
    fn dialog_free(&self, me: ShipId) -> bool {
        !self.script_dialogs_busy
            && self.form_now.is_none_or(|f| f == "StarMap")
            && self
                .ships
                .get(&me)
                .is_some_and(crate::ship_talk::in_open_space)
            && (self.dialog_player(me)).is_some_and(|p| {
                self.players[&p].dead.is_none() && self.players[&p].ship_talk.is_none()
            })
    }

    /// Собеседник `Dialog` игрока `me` — корабль мира; из кораблей игроков — только свой, названный ссылкой:
    /// `Dialog(Player())`. С чужим — только обмен.
    fn dialog_target(&self, me: ShipId, k: ShipId) -> bool {
        self.ships.contains_key(&k) && (k == me || !self.players.values().any(|p| p.ship == k))
    }

    /// В сутках корабль должен быть в звезде игрока; вне суток звезда не проверяется.
    fn dialog_near(&self, me: ShipId, k: ShipId) -> bool {
        !self.script_flow.in_day
            || self.ships.get(&k).map(|s| s.star) == self.ships.get(&me).map(|s| s.star)
    }

    /// Исполнить диалог `d` скрипта `i` (его код — `code`): реплика, которую он поставил, иначе −1. `CurShip` прежний: код
    /// не знает, для кого его зовут; `cur` — он же, когда код уже ушёл дальше.
    fn dialog_reply(
        &mut self,
        i: usize,
        d: usize,
        code: &[mv_script::lang::Stmt],
        cur: Option<ShipId>,
    ) -> i32 {
        let cur = cur.unwrap_or_else(|| {
            (self.ai.scripts.scripts.get(i))
                .and_then(|r| r.init_vars.iter().find(|v| v.name == "CurShip"))
                .and_then(|v| Host::obj(&v.value, REF_SHIP))
                .unwrap_or(0)
        });
        self.last_dialog.insert(i, d);
        let busy = std::mem::replace(&mut self.script_dialogs_busy, true);
        let buf = self.run_block(i, code, cur, Some(DialogBuf::default()));
        self.script_dialogs_busy = busy;
        buf.map_or(-1, |b| b.reply)
    }

    /// Переменные скрипта `i`, кроме `CurShip`: по ним видно, что разговор что-то поменял.
    fn script_vars(&self, i: usize) -> Vec<Value> {
        (self.ai.scripts.scripts.get(i).into_iter())
            .flat_map(|r| r.init_vars.iter().chain(&r.turn_vars))
            .filter(|v| v.name != "CurShip")
            .map(|v| v.value.clone())
            .collect()
    }

    /// Разговор игрока корабля `me` закрыт: оставить его, если он что-то поменял.
    pub(crate) fn dialog_closed(&mut self, me: ShipId) {
        let mut held = std::mem::take(&mut self.held_dialogs);
        held.retain_mut(|h| {
            h.call.me != me
                || (h.vars.take()).is_none_or(|was| was != self.script_vars(h.call.script))
        });
        self.held_dialogs = held;
    }

    fn dialog_again(&mut self, c: DialogCall) -> Option<DialogCall> {
        let Some(d) = c.dialog.filter(|_| c.day) else {
            return Some(c);
        };
        let same = |h: &HeldDialog| {
            (h.call.me, h.call.script, h.call.dialog) == (c.me, c.script, c.dialog)
        };
        if !self.held_dialogs.iter().any(same) {
            return Some(c);
        }
        let code = (self.ai.scripts.scripts.get(c.script))
            .and_then(|r| self.script_code.get(&r.file))
            .and_then(|k| k.dialogs.get(d).cloned())?;
        let reply = self.dialog_reply(c.script, d, &code, Some(c.caller));
        (reply >= 0).then_some(DialogCall {
            reply: Some(reply),
            ..c
        })
    }

    /// Открыть ждущие разговоры `Dialog`: каждому игроку по одному, пока у него нет окна; в сутках — после их расчёта.
    pub(crate) fn open_script_dialogs(&mut self) {
        if self.script_dialogs_busy || self.script_flow.in_day {
            return;
        }
        self.script_dialogs_busy = true;
        self.open_script_dialogs_now();
        self.script_dialogs_busy = false;
    }

    fn open_script_dialogs_now(&mut self) {
        // Окно другого игрока чужих заявок не держит; игрока больше нет — заявка пропадает.
        while let Some(i) = self.script_dialogs.iter().position(|c| {
            self.dialog_player(c.me)
                .is_none_or(|p| self.players[&p].ship_talk.is_none())
        }) {
            let c = self.script_dialogs.remove(i);
            let me = c.me;
            let Some(player) = self.dialog_player(me) else {
                continue;
            };
            // Место игрока проверено в миг вызова: скрипт уже получил 1. Сел или
            // пристыковался за эти сутки — у клиента сперва окно космоса, потом экран места; ушёл в гипер — окно уже в прыжке.
            let here = self.ships.contains_key(&me) && self.players[&player].dead.is_none();
            let there = c.planet.is_some() || self.ships.contains_key(&c.ship);
            if !here || !there {
                self.script_log.push(format!(
                    "Dialog с {}: игрок погиб или собеседника нет",
                    c.ship
                ));
                continue;
            }
            // Код окна — у того, кому вызов принят.
            let old = self.script_speaker.replace(me);
            // Новый вход в разговор: прежние правила `AddDialogBlock` сняты.
            self.blocks_clear(me);
            let Some(c) = self.dialog_again(c) else {
                self.script_speaker = old;
                continue;
            };
            if c.day && c.dialog.is_some() {
                self.held_dialogs.push(HeldDialog {
                    call: c,
                    vars: Some(self.script_vars(c.script)),
                });
            }
            let talk = match c.reply {
                None => self.talk_opened(me, c.ship),
                Some(reply) => self.dialog_opened(me, c, reply),
            };
            // Обычный конец разговора, а не конец боя с Келлером: тот узнаётся по говорящему.
            self.script_speaker = None;
            if let Some(mut t) = talk {
                // Собеседник остался позади: ни торговли, ни требований, ни приказов — только слова скрипта и «выход».
                if self.ships.get(&me).is_some_and(Ship::in_hyper) {
                    t.answers.retain(|a| a.act.only_words());
                }
                self.set_ship_talk(player, t);
            }
            self.script_speaker = old;
        }
    }
}
