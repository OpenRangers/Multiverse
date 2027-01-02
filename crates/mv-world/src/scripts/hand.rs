use super::{Host, REF_ITEM, script_player, ship_ref};
use crate::modal::ScriptUi;
use crate::shipcmd::use_item::{ART_TRANCLUCATOR, ART_TRANSMITTER};
use mv_core::ml::ShipHand;
use mv_script::Value;

type ResultValue = Result<Value, String>;
const ERR: &str = "Error.Script FormShipCurItem";

impl Host<'_> {
    fn ship_form(&self) -> bool {
        self.w.ui_forms.is_empty()
            && self
                .w
                .ui_hand
                .as_ref()
                .is_some_and(|h| Some(h.ship) == script_player(self.w))
    }
    /// Экран корабля — самое внутреннее окно: код руки, применения предмета или элементов этого экрана.
    fn ship_on_top(&self) -> bool {
        self.ship_form()
            || self.w.ui_forms.is_empty()
                && (self.w.item_in_use.is_some()
                    || self.w.script_flow.ui_form.as_deref() == Some("Ship"))
    }

    /// На планете или станции у игрока скриптов ждёт заявка: `FormChange('Ship')` ничего не открывает.
    pub(super) fn ship_screen_waits(&self) -> bool {
        script_player(self.w).is_some_and(|sid| {
            let s = self.w.ships.get(&sid);
            s.is_some_and(|s| s.planet.is_some() || s.docked.is_some()) && self.w.script_waits(sid)
        })
    }

    /// `ScriptActionsRun()`: разбудить выдачу заявок. На экране корабля в космосе при ждущей заявке экран
    /// закрывается, рука возвращается на место, остаток кода не исполняется.
    pub(super) fn script_actions_run(&mut self) -> ResultValue {
        self.w.requests_wake = true;
        let Some(sid) = script_player(self.w) else {
            return Ok(Value::Empty);
        };
        let space = self.w.ships.get(&sid).is_some_and(|s| s.in_space());
        if space && self.ship_on_top() && self.w.script_waits(sid) {
            self.ui_ask("FormChange", &[Value::Str("StarMap".into())])?;
            if self.w.ui_hand.is_some() {
                self.w.return_hand();
            }
            self.w.script_flow.stop = true;
        }
        Ok(Value::Empty)
    }

    pub(super) fn hand_api(&mut self, name: &str, a: &[Value]) -> Option<ResultValue> {
        Some(match name {
            "FormShipCurItem" => self.form_ship_cur_item(a),
            "UpdateFormShip" => {
                // Экран перечитывается, предмет остаётся в руке; остаток кода молча не исполняется.
                if self.ship_on_top() {
                    self.ui_event(ScriptUi::ShipUpdate(None));
                    self.w.script_flow.stop = true;
                }
                Ok(Value::Empty)
            }
            "StarMapBlinkingMessage" => {
                if a.len() != 1 {
                    return Some(Err("Error.Script StarMapBlinkingMessage".into()));
                }
                self.ui_event(ScriptUi::LargeHelp(super::uicode::txt(a.first())));
                Ok(Value::Empty)
            }
            "OnUseCodeMissileDef" => {
                if let Some(sid) =
                    script_player(self.w).filter(|id| self.w.ships[id].player.is_some())
                {
                    if self.w.ships[&sid].in_space() {
                        self.w.use_missile_def(sid);
                        self.note("FormShip.UseMissileDef");
                    } else {
                        self.sound_note("Sound.NoMoney", "FormShip.UseOnlyInSpace");
                    }
                }
                Ok(Value::Empty)
            }
            "OnUseCodeTranclucator" => Ok(self.use_player_drone(a.first())),
            "OnUseCodeTransmitter" => {
                self.use_player_beacon(a);
                Ok(Value::Empty)
            }
            "OnUseCodeBlackHole" => Ok(self.use_player_hole(a.first())),
            _ => return None,
        })
    }

    fn form_ship_cur_item(&mut self, a: &[Value]) -> ResultValue {
        if !self.ship_form() {
            return Err(ERR.into());
        }
        let h = self.w.ui_hand.as_ref().unwrap();
        let hand = h.hand;
        let old = match hand {
            ShipHand::Item(id) if self.w.ai.script_items.contains_key(&id) => {
                Value::Dword(REF_ITEM | id)
            }
            _ => Value::Dword(0),
        };
        let Some(q) = a.first() else { return Ok(old) };
        let Value::Str(q) = q else {
            return Err(ERR.into());
        };
        let (kind, count, cost) = match hand {
            ShipHand::Goods { kind, count, store } => (
                kind,
                count,
                self.w
                    .hand_cost(h.goods_owner(store), kind, count, store)
                    .unwrap_or(0),
            ),
            _ => (0, 0, 0),
        };
        Ok(match q.as_str() {
            "MoveType" => Value::Int(self.w.hand_move_type(hand)),
            "StackableType" => Value::Int(i32::from(kind)),
            "StackableCount" => Value::Int(count as i32),
            "StackableCost" => Value::Int(cost),
            "PutBack" => {
                self.w.return_hand();
                Value::Empty
            }
            "Destroy" => {
                self.w.detach_hand(true, None);
                Value::Empty
            }
            "Detach" => {
                self.w.detach_hand(false, None);
                old
            }
            "Replace" => {
                let Some(id) = a.get(1).and_then(|v| Self::obj(v, REF_ITEM)).filter(|id| {
                    self.w.ai.script_items.contains_key(id) && hand != ShipHand::Item(*id)
                }) else {
                    return Err(format!("{ERR} - no replacing item"));
                };
                if old == Value::Dword(0) {
                    return Err(format!("{ERR} - no item to replace"));
                }
                self.w.detach_hand(false, Some(id));
                old
            }
            _ => return Err(format!("{ERR} - query not recognized: {q}")),
        })
    }

    fn note(&mut self, key: &str) {
        self.ui_event(ScriptUi::UseNote { key: key.into() })
    }
    fn sound_note(&mut self, sound: &str, key: &str) {
        self.ui_event(ScriptUi::Sound { key: sound.into() });
        self.note(key);
    }
    /// Окно применения с подставленной меткой `tag`: клиенту — готовый текст, своё окно команды он не показывает.
    fn use_box(&mut self, sid: u32, sound: &str, key: &str, tag: &str, value: &str) {
        self.sound_note(sound, "");
        let text = self.w.lines(key).replace(tag, &crate::talk::yellow(value));
        self.w.script_boxes.push((sid, text));
    }

    /// Предмет функций применения: тот, чей код идёт, если он годится, иначе аргумент.
    fn used_item(&mut self, arg: Option<&Value>, fits: impl Fn(u8) -> bool) -> Option<u32> {
        let arg = arg.and_then(|v| Self::obj(v, REF_ITEM));
        (self.w.item_in_use.into_iter().chain(arg))
            .find(|&id| self.item_mut(id).is_some_and(|it| fits(it.kind)))
    }

    /// `OnUseCodeTransmitter([предмет[, показ]])`: `показ` ≠ 0 — как применение на экране корабля, со
    /// звуками и окнами; 0 — молча и без проверки места.
    fn use_player_beacon(&mut self, a: &[Value]) {
        let Some(sid) = script_player(self.w).filter(|id| self.w.ships[id].player.is_some()) else {
            return;
        };
        let Some(id) = self.used_item(a.first(), |kind| kind == ART_TRANSMITTER) else {
            return;
        };
        let show = a.get(1).is_none_or(|v| mv_script::run::to_int(v) != 0);
        let s = &self.w.ships[&sid];
        if show && !(s.in_space() && s.docked.is_none()) {
            self.sound_note("Sound.NoMoney", "FormShip.UseOnlyInSpace");
            return;
        }
        let charge = self.item_mut(id).map_or(0, |it| it.power);
        let need = self.w.rules.balance.stores.charge - charge;
        if need > 0 {
            if show {
                let key = "FormShip.NotUseTransmitter";
                self.use_box(sid, "Sound.NoMoney", key, "<Count>", &need.to_string());
            }
            return;
        }
        self.w.fire_beacon(sid, charge);
        if let Some(it) = self.item_mut(id) {
            it.power = 0;
        }
        if show {
            let star = self.w.ships[&sid].star;
            let name = self
                .w
                .stars
                .get(&star)
                .map_or(String::new(), |s| s.name.clone());
            let key = "FormShip.UseTransmitter";
            self.use_box(sid, "Sound.UseATranc", key, "<Star>", &name);
        }
    }

    /// `OnUseCodeBlackHole([предмет])`: годится любой артефакт, он уничтожается; итог — новая дыра,
    /// при отказе — 0.
    fn use_player_hole(&mut self, arg: Option<&Value>) -> Value {
        let none = Value::Dword(0);
        let Some(sid) = script_player(self.w).filter(|id| self.w.ships[id].player.is_some()) else {
            return none;
        };
        let Some(id) = self.used_item(arg, |kind| (8..=41).contains(&kind)) else {
            return none;
        };
        let s = &self.w.ships[&sid];
        if !(s.in_space() && s.docked.is_none()) {
            self.sound_note("Sound.NoMoney", "FormShip.UseOnlyInSpace");
            return none;
        }
        if (self.w.ui_hand.as_ref()).is_some_and(|h| h.ship == sid && h.hand == ShipHand::Item(id))
        {
            self.w.return_hand();
        }
        // До создания дыры проверяем возможность списания. Магазин, находки
        // и хранилище доступны поиску, но применять там артефакт нельзя.
        if !self.w.ai.script_items.contains_key(&id)
            && !self.w.ships[&sid]
                .gear
                .equipment
                .iter()
                .chain(&self.w.ships[&sid].gear.artifacts)
                .any(|it| it.id == id)
        {
            return none;
        }
        let Some(hole) = self.w.open_black_hole(sid) else {
            return none;
        };
        let Some(it) = self.take_anywhere(id) else {
            self.w.holes.remove(&hole);
            return none;
        };
        self.w.refresh(sid);
        self.w.destroyed_gear(&it);
        Value::Dword(super::api_more::REF_HOLE | hole)
    }

    fn use_player_drone(&mut self, arg: Option<&Value>) -> Value {
        let Some(sid) = script_player(self.w).filter(|id| self.w.ships[id].player.is_some()) else {
            return Value::Empty;
        };
        let id = self
            .w
            .item_in_use
            .into_iter()
            .chain(arg.and_then(|v| Self::obj(v, REF_ITEM)))
            .find(|&id| {
                self.item_mut(id)
                    .is_some_and(|it| it.kind == ART_TRANCLUCATOR)
            });
        let Some(id) = id else { return Value::Empty };
        if self
            .w
            .ui_hand
            .as_ref()
            .is_some_and(|h| h.ship == sid && h.hand == ShipHand::Item(id))
        {
            self.w.return_hand();
        }
        let packed = self.w.drone_records.get(&id).map(|d| d.id);
        let s = &self.w.ships[&sid];
        let open = s.in_space() && s.docked.is_none();
        match self.w.release_player_drone(sid, id) {
            Ok(()) => {
                self.w.refresh(sid);
                self.sound_note(
                    "Sound.UseATranc",
                    if open { "" } else { "FormShip.UseTranclucator" },
                );
            }
            Err(crate::cmd::Reject::NoHangarPlace) => {
                self.sound_note("Sound.NoMoney", "FormShip.NotUseTranclucator")
            }
            Err(_) => return Value::Empty,
        }
        self.w
            .ships
            .values()
            .find(|s| {
                s.ai.drone
                    .as_ref()
                    .is_some_and(|d| d.master == sid && d.item.as_ref().is_some_and(|i| i.id == id))
            })
            .map(|s| s.id)
            .or(packed)
            .map_or(Value::Dword(0), ship_ref)
    }
}
