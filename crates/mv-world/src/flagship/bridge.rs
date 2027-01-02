//! Мостик флагмана: режим «станции» корабля игрока — разговор `FormRuins.Bridge.*`.
//!
//! Вход — [`Command::BridgeOpen`] (клавиша `B`, кнопка `DestrInto`), если у корпуса признак флагмана > 0 и игрок не в
//! гипере. Разговор — обычный [`StationTalk`] со служебной станцией ( [`StationTalk::is_bridge`]), ответы —
//! [`Act::Bridge`].
//! «Вернуться к пилотированию» — выход `exit = "bridge_exit"`; «к карте» дыры — выход `bridge_map`, затем
//! [`Command::BridgeHole`] со звездой назначения. Цель перехватчиков с карты звезды (клавиша `N`) —
//! [`Command::InterceptorTarget`].
//!
//! Служебная база хранится отдельно. Стыковка виртуальная, место корабля сохраняется до выхода.

use super::*;
use crate::cmd::{Command, Reject};
use crate::talk::{Act, StationTalk, TalkLine, yellow};

/// Станция-двойник игрока и параметры последнего входа.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BridgeState {
    pub station: Ship,
    pub mode: i32,
    pub text: String,
    pub image: String,
    #[serde(skip)]
    pub pending: bool,
    /// Реплика собрана и ещё не отправлена игроку.
    #[serde(skip)]
    pub publish: bool,
    /// Магазин запрашивает скрипт мостика. До события входа на экран его
    /// временный ассортимент ещё не собран и покупать ничего нельзя.
    #[serde(default)]
    pub shop_requested: bool,
    #[serde(default)]
    pub shop_open: bool,
}

impl World {
    fn ensure_bridge(&mut self, sid: ShipId) {
        if !self.bridges.contains_key(&sid)
            && let Some(s) = self.ships.get(&sid)
        {
            let station = self.service_station(s.star);
            self.bridges.insert(
                sid,
                BridgeState {
                    station,
                    mode: 0,
                    text: String::new(),
                    image: String::new(),
                    pending: false,
                    publish: false,
                    shop_requested: false,
                    shop_open: false,
                },
            );
        }
    }

    pub fn prepare_bridges(&mut self) {
        let before = self.ai.rng;
        let mut ids = self.players.values().map(|p| p.ship).collect::<Vec<_>>();
        ids.extend(self.ships.values().filter(|s| s.human).map(|s| s.id));
        for sid in ids {
            self.ensure_bridge(sid);
        }
        self.ai.first_rng = (self.ai.rng != before).then_some(before);
    }

    /// Загружена запись, создавшая двойников: генератор галактики — до их создания ([`World::prepare_bridges`]).
    pub fn restore_first_rng(&mut self) {
        if let Some(rng) = self.ai.first_rng.take() {
            self.ai.rng = rng;
        }
    }

    // При принудительном закрытии или загрузке нет клиента со старым окном.
    // Завершаем выданный скриптом магазин, пока ещё доступен двойник. Скрипт
    // возвращает непроданный товар владельцу и снимает временные эффекты.
    fn return_bridge_stock(&mut self, sid: ShipId) {
        if !self
            .bridges
            .get_mut(&sid)
            .is_some_and(|b| std::mem::take(&mut b.shop_open))
        {
            return;
        }
        let form = self.form_now.replace("EquipmentShop");
        let speaker = self.script_speaker.replace(sid);
        let modal = std::mem::take(&mut self.modal.on);
        self.form_event(sid, false);
        self.modal.on = modal;
        self.script_speaker = speaker;
        self.form_now = form;
        if let Some(p) = self.player_of_ship(sid) {
            self.shop_screen_gone(p);
        }
    }

    pub(crate) fn close_bridge(&mut self, sid: ShipId) {
        self.return_bridge_stock(sid);
        if let Some(st) = self.bridges.get_mut(&sid) {
            st.mode = 0;
            st.pending = false;
            st.publish = false;
            st.shop_requested = false;
            st.shop_open = false;
            st.text.clear();
            st.image.clear();
        }
    }

    /// Сутки с открытым мостиком кончились посадкой или стыковкой (в партии их может закончить таймер): место
    /// показывает свой экран, мостик закрыт.
    pub(crate) fn bridge_landed(&mut self, sid: ShipId) {
        if self.bridge_mode(sid) == 0 {
            return;
        }
        let shown = self.bridge_shown(sid);
        self.close_bridge(sid);
        if shown && let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
            p.station = None;
        }
    }

    /// У игрока корабля `sid` открыт разговор мостика.
    pub(crate) fn bridge_shown(&self, sid: ShipId) -> bool {
        (self.players.values().find(|p| p.ship == sid))
            .and_then(|p| p.station.as_ref())
            .is_some_and(|t| t.is_bridge() || self.bridge_station_active(t.station))
    }

    /// Станция `station` — двойник мостика в режиме (номер > 0): разговор на ней — мостик, даже если скрипты спрятали
    /// его ответ «выход» (`AddDialogBlock`, режимы бортового компьютера ExpPilotBridge).
    pub fn bridge_station_active(&self, station: ShipId) -> bool {
        station != 0
            && self
                .bridges
                .values()
                .any(|b| b.mode > 0 && b.station.id == station)
    }

    pub fn bridge_shop(&self, sid: ShipId) -> Option<&Ship> {
        self.bridges
            .get(&sid)
            .filter(|b| b.mode > 0 && b.shop_open)
            .map(|b| &b.station)
    }

    pub(crate) fn shop_station_mut(&mut self, id: ShipId) -> Option<&mut Ship> {
        self.ships.get_mut(&id).or_else(|| {
            self.bridges
                .values_mut()
                .find(|b| b.mode > 0 && b.station.id == id)
                .map(|b| &mut b.station)
        })
    }

    pub fn bridge_panel(&self, station: ShipId) -> Option<String> {
        let mode = self
            .bridges
            .values()
            .find(|b| b.station.id == station)?
            .mode;
        self.cfg_main
            .get(&format!("Data.CustomBridges.{mode}.PanelName"))
            .filter(|key| !key.is_empty())
            .map(str::to_owned)
            .or_else(|| (mode == 1).then(|| "PanelPeopleHolo".into()))
    }

    pub(crate) fn bridge_mode(&self, sid: ShipId) -> i32 {
        self.bridges.get(&sid).map_or(0, |b| b.mode)
    }

    /// Станция `st` — двойник корабля `sid` в режиме мостика (номер > 0).
    pub(crate) fn is_bridge_twin(&self, sid: ShipId, st: ShipId) -> bool {
        st != 0
            && self
                .bridges
                .get(&sid)
                .is_some_and(|b| b.mode > 0 && b.station.id == st)
    }

    /// Фон мостика: второй аргумент `PlayerBridge`, иначе `CustomBridges.<номер>.BGI`, у режима 1 —
    /// `Bm.FormRuins.2DestroyerBridgebg`.
    pub(crate) fn bridge_background(&self, sid: ShipId) -> Option<String> {
        let mode = self.bridge_mode(sid);
        self.bridges
            .get(&sid)
            .filter(|st| !st.image.is_empty())
            .map(|st| st.image.clone())
            .or_else(|| {
                self.cfg_main
                    .get(&format!("Data.CustomBridges.{mode}.BGI"))
                    .filter(|key| !key.is_empty())
                    .map(str::to_owned)
            })
            .or_else(|| (mode == 1).then(|| "Bm.FormRuins.2DestroyerBridgebg".into()))
    }

    /// Разговор мостика с начала: тем же порядком, что у станции —
    /// приветствие режима и третий блок скриптов (вставки, перехваты, `AddDialogBlock`).
    pub(crate) fn bridge_menu(&mut self, sid: ShipId) -> StationTalk {
        let st = self.bridges.get(&sid).map_or(0, |b| b.station.id);
        if self.bridge_mode(sid) <= 0 || st == 0 {
            return self.bridge_talk(sid, Bridge::Main);
        }
        self.station_build(sid, st, None)
    }

    /// `PlayerBridge` из кода скрипта: экран станции открывается заново после кода, а не внутри него (вложенный третий
    /// блок посреди исполнения скрипта). Вызывается после команды игрока и в конце суток.
    pub(crate) fn bridge_refresh(&mut self) {
        let due: Vec<ShipId> = self
            .bridges
            .iter()
            .filter(|(_, b)| b.pending)
            .map(|(&sid, _)| sid)
            .collect();
        for sid in due {
            if let Some(b) = self.bridges.get_mut(&sid) {
                b.pending = false;
                b.publish = true;
            }
            if self.bridge_mode(sid) <= 0 {
                continue;
            }
            let talk = self.bridge_menu(sid);
            if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
                p.ship_screen = None;
                p.station = Some(talk);
            }
        }
    }

    /// Однократный выход к карте нельзя воспроизводить при повторном входе.
    pub fn bridge_sent(&mut self, player: PlayerId) {
        let Some(p) = self.players.get_mut(&player) else {
            return;
        };
        if let Some(b) = self.bridges.get_mut(&p.ship) {
            b.publish = false;
        }
        if p.station
            .as_ref()
            .is_some_and(|t| t.is_bridge() && t.exit.is_some())
        {
            p.station = None;
        }
    }

    pub(crate) fn script_bridge(&mut self, sid: ShipId, mode: i32, text: String, image: String) {
        let Some(star) = self.ships.get(&sid).map(|s| s.star) else {
            return;
        };
        let talk = if mode > 0 {
            self.ensure_bridge(sid);
            let st = self.bridges.get_mut(&sid).unwrap();
            st.mode = mode;
            st.station.star = star;
            st.text = text;
            st.image = image;
            self.bridge_talk(sid, Bridge::Main)
        } else {
            if self.bridge_mode(sid) == 0 {
                return;
            }
            self.close_bridge(sid);
            self.bridge_talk(sid, Bridge::Exit)
        };
        if let Some(p) = self.players.values_mut().find(|p| p.ship == sid) {
            p.ship_screen = None;
            p.station = Some(talk);
        }
    }

    /// Разговор не сериализуется вместе с игроком. Восстановить его по режиму — тем же входом, что и [`World::bridge_open`]:
    /// у режимов скриптов (3, 10…14 модов SRU) приветствие и ответы даёт третий блок.
    pub fn restore_bridge_talks(&mut self) {
        for p in self.players.values_mut() {
            if p.station
                .as_ref()
                .is_some_and(|t| t.is_bridge() && t.exit.is_some())
            {
                p.station = None;
            }
        }
        let active = self
            .players
            .values()
            .filter(|p| {
                self.bridge_mode(p.ship) > 0 && !p.station.as_ref().is_some_and(|t| t.is_bridge())
            })
            .map(|p| (p.id, p.ship))
            .collect::<Vec<_>>();
        for (id, ship) in active {
            self.return_bridge_stock(ship);
            let talk = self.bridge_menu(ship);
            if let Some(p) = self.players.get_mut(&id) {
                p.station = Some(talk);
            }
        }
    }
}

/// Ответы мостика: код и число (корабль, стратегия, номер вопроса).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Bridge {
    Main,
    Shields,
    Hole,
    HoleMap,
    Interceptors,
    Help,
    HelpAnswer(u8),
    Exit,
    CallOffAsk,
    CallOffAll,
    CallOffShip(ShipId),
    DurationAsk,
    DurationMore,
    DurationLess,
    TargetAsk,
    TargetCancelManual,
    TargetShip(ShipId),
    Targeting,
    Strategy(u8),
}

const K: &str = "FormRuins.Bridge.";

impl World {
    fn bk(&self, key: &str) -> String {
        self.lines(&format!("{K}{key}"))
    }

    /// Команды мостика; `None` — команда не отсюда.
    pub(crate) fn bridge_command(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        cmd: &Command,
    ) -> Option<Result<(), Reject>> {
        Some(match cmd {
            Command::BridgeOpen => self.bridge_open(player, sid),
            Command::BridgeHole { star } => self.bridge_hole(player, sid, *star),
            Command::InterceptorTarget { target } => self.interceptor_target(sid, *target),
            _ => return None,
        })
    }

    /// Вход на мостик: признак флагмана > 0, не в гипере. Номер режима := признак флагмана.
    pub(crate) fn bridge_open(&mut self, player: PlayerId, sid: ShipId) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let mode = flagship(s);
        if mode == 0 || s.hyper {
            return Err(Reject::NoBridge);
        }
        if !self.players.contains_key(&player) {
            return Err(Reject::NoPlayer);
        }
        self.script_bridge(sid, i32::from(mode), String::new(), String::new());
        let talk = self.bridge_menu(sid);
        if let Some(p) = self.players.get_mut(&player) {
            p.station = Some(talk);
        }
        Ok(())
    }

    /// Ответ мостика: новый разговор.
    pub(crate) fn bridge_answer(&mut self, sid: ShipId, b: Bridge) -> StationTalk {
        let next = match b {
            Bridge::Shields => {
                if let Some(c) = self.ships.get_mut(&sid).and_then(capital_mut)
                    && c.energy >= self.rules.balance.swarm.switch
                {
                    c.shields = !c.shields;
                    c.energy = (c.energy - self.rules.balance.swarm.switch).max(0);
                }
                Bridge::Main
            }
            Bridge::CallOffAll => {
                let ids: Vec<ShipId> = self.swarm_targets(sid);
                for t in ids {
                    self.call_off(t);
                }
                Bridge::Interceptors
            }
            Bridge::CallOffShip(t) => {
                if self.ships.get(&t).is_some_and(|x| x.ai.swarm.1 == sid) {
                    self.call_off(t);
                }
                // Цели ещё есть — снова окно отзыва.
                if self.swarm_count(sid) > 0 {
                    Bridge::CallOffAsk
                } else {
                    Bridge::Interceptors
                }
            }
            Bridge::DurationMore | Bridge::DurationLess => {
                if let Some(c) = self.ships.get_mut(&sid).and_then(capital_mut) {
                    let p = c.passes_with(&self.rules.balance.swarm);
                    c.passes = if b == Bridge::DurationMore {
                        (p + 1).min(self.rules.balance.swarm.pass_max)
                    } else {
                        p.saturating_sub(1).max(self.rules.balance.swarm.pass_min)
                    };
                }
                Bridge::DurationAsk
            }
            Bridge::TargetCancelManual => {
                if let Some(c) = self.ships.get_mut(&sid).and_then(capital_mut) {
                    c.target = 0;
                }
                Bridge::Interceptors
            }
            Bridge::TargetShip(t) => {
                let ok = self
                    .ships
                    .get(&sid)
                    .zip(self.ships.get(&t))
                    .is_some_and(|(s, x)| self.interceptor_reach(s, x) && self.can_target(s, x));
                if ok && let Some(c) = self.ships.get_mut(&sid).and_then(capital_mut) {
                    c.target = t;
                }
                Bridge::Interceptors
            }
            Bridge::Strategy(n) => {
                if let Some(c) = self.ships.get_mut(&sid).and_then(capital_mut)
                    && usize::from(n) < STRATEGY_KEYS.len()
                {
                    c.strategy = n;
                }
                Bridge::Interceptors
            }
            other => other,
        };
        let talk = if next == Bridge::Main {
            self.bridge_menu(sid)
        } else {
            self.bridge_talk(sid, next)
        };
        if talk.exit.is_some() {
            self.close_bridge(sid);
        }
        talk
    }

    /// Станции — только те, что игрок может выбрать целью; прочие корабли — все.
    fn can_target(&self, s: &Ship, t: &Ship) -> bool {
        !t.is_station() || self.ship_aimable(s, t.id).is_ok()
    }

    /// Цели перехватчиков корабля `sid` по звёздам в порядке расстояний от его звезды, внутри — по списку звезды.
    fn swarm_targets(&self, sid: ShipId) -> Vec<ShipId> {
        let Some(me) = self.ships.get(&sid) else {
            return Vec::new();
        };
        let at = self.stars.get(&me.star).map_or((0.0, 0.0), |s| (s.x, s.y));
        let mut v: Vec<(f64, StarId, u32, ShipId)> = self
            .ships
            .values()
            .filter(|t| under_swarm(t) && t.ai.swarm.1 == sid)
            .map(|t| {
                let d = self
                    .stars
                    .get(&t.star)
                    .map_or(0.0, |s| (s.x - at.0).hypot(s.y - at.1));
                (d, t.star, t.list_pos, t.id)
            })
            .collect();
        v.sort_by(|a, b| (a.0.total_cmp(&b.0)).then((a.1, a.2, a.3).cmp(&(b.1, b.2, b.3))));
        v.into_iter().map(|x| x.3).collect()
    }

    /// Строка ответа.
    fn bline(&self, id: u32, text: String, blocked: bool, b: Bridge) -> TalkLine {
        TalkLine {
            id,
            text: format!("- {text}"),
            blocked,
            act: Act::Bridge(b),
        }
    }

    /// Подстановки приветствия и меню перехватчиков.
    fn bridge_fill(&self, sid: ShipId, text: &str) -> String {
        let Some(s) = self.ships.get(&sid) else {
            return text.to_string();
        };
        let c = capital(s).copied().unwrap_or_default();
        // Имя цели — жёлтым, подписи вместо него — без цвета.
        let next = if s.hyper || !open(s) {
            self.bk("BridgeInterceptorsNextTargetNotNormalSpace")
        } else if c.energy < c.deploy_cost_with(&self.rules.balance.swarm) {
            self.bk("BridgeInterceptorsNextTargetNoEnergy")
        } else if c.target != 0 && self.ships.contains_key(&c.target) {
            yellow(&self.full_ship_name(c.target))
        } else if c.strategy == STRATEGY_MANUAL {
            self.bk("BridgeInterceptorsNextTargetOff")
        } else if let Some(t) = self.strategy_target(sid, c.strategy) {
            yellow(&self.full_ship_name(t))
        } else {
            self.bk("BridgeInterceptorsNextTargetMissing")
        };
        let strategy = self.bk(&format!(
            "BridgeInterceptorsTargetingStrategy{}",
            STRATEGY_KEYS[usize::from(c.strategy).min(STRATEGY_KEYS.len() - 1)]
        ));
        let shield = self.bk(if c.shields {
            "BridgeImpulseShieldsStatusOn"
        } else {
            "BridgeImpulseShieldsStatusOff"
        });
        text.replace("<EnergyMax>", &yellow(&c.energy_max.to_string()))
            .replace("<Energy>", &yellow(&c.energy.to_string()))
            .replace("<ShieldMode>", &yellow(&shield))
            .replace("<Count>", &yellow(&self.swarm_count(sid).to_string()))
            .replace("<Ship>", &next)
            .replace("<Strategy>", &yellow(&strategy))
            .replace(
                "<Duration>",
                &yellow(&c.passes_with(&self.rules.balance.swarm).to_string()),
            )
            .replace(
                "<DeployCost>",
                &yellow(&c.deploy_cost_with(&self.rules.balance.swarm).to_string()),
            )
    }

    /// Разговор мостика на экране `b`.
    pub(crate) fn bridge_talk(&self, sid: ShipId, b: Bridge) -> StationTalk {
        let mut t = StationTalk::default();
        let Some(s) = self.ships.get(&sid) else {
            return t;
        };
        let c = capital(s).copied().unwrap_or_default();
        let space = !s.hyper && open(s);
        let mut lines = Vec::new();
        let mut add = |text: String, blocked: bool, b: Bridge| {
            let id = lines.len() as u32;
            lines.push(self.bline(id, text, blocked, b));
        };
        let mode = self.bridge_mode(sid);
        t.background = self.bridge_background(sid);
        t.station = self.bridges.get(&sid).map_or(0, |st| st.station.id);
        // Номер режима > 1 без скриптов — `text missing` и «выход»; вставки скриптов — [`World::bridge_menu`].
        if mode > 1 && !matches!(b, Bridge::Exit) {
            t.text = "text missing".into();
            add(self.bk("BridgeExit"), false, Bridge::Exit);
            t.answers = lines;
            return t;
        }
        match b {
            Bridge::Exit => {
                t.exit = Some("bridge_exit".into());
                return t;
            }
            Bridge::HoleMap => {
                t.exit = Some("bridge_map".into());
                return t;
            }
            Bridge::Hole => {
                if s.ai.no_jump {
                    t.text = self.bk("BridgeBHHyperLock");
                    add(
                        self.text_or("FormRuins.I_Continue", "Далее"),
                        false,
                        Bridge::Main,
                    );
                } else {
                    t.text = self.bk("BridgeBHChooseDestination").replace(
                        "<Cost>",
                        &yellow(&self.rules.balance.swarm.hole.to_string()),
                    );
                    add(self.bk("BridgeBHToStarMap"), false, Bridge::HoleMap);
                    add(self.bk("BridgeBHCancel"), false, Bridge::Main);
                }
            }
            Bridge::Help => {
                t.text = self
                    .bk("BridgeHelpChoose")
                    .replace(
                        "<SwitchCost>",
                        &yellow(&self.rules.balance.swarm.switch.to_string()),
                    )
                    .replace(
                        "<BHCost>",
                        &yellow(&self.rules.balance.swarm.hole.to_string()),
                    );
                for n in 1..=5u8 {
                    add(
                        self.bk(&format!("BridgeHelpQuestion{n}")),
                        false,
                        Bridge::HelpAnswer(n),
                    );
                }
                add(self.bk("BridgeHelpCancel"), false, Bridge::Main);
            }
            Bridge::HelpAnswer(n) => {
                t.text = self
                    .bk(&format!("BridgeHelpAnswer{n}"))
                    .replace(
                        "<SwitchCost>",
                        &yellow(&self.rules.balance.swarm.switch.to_string()),
                    )
                    .replace(
                        "<BHCost>",
                        &yellow(&self.rules.balance.swarm.hole.to_string()),
                    );
                add(self.bk("BridgeHelpMoreQuestions"), false, Bridge::Help);
                add(self.bk("BridgeHelpNoQuestions"), false, Bridge::Main);
            }
            Bridge::CallOffAsk => {
                let ids = self.swarm_targets(sid);
                // Перевод строки — после каждого имени, и последнего тоже.
                let list: String = ids
                    .iter()
                    .map(|&x| format!("{}\n", yellow(&self.full_ship_name(x))))
                    .collect();
                t.text = self
                    .bk("BridgeInterceptorsCallOffChoose")
                    .replace("<Count>", &yellow(&ids.len().to_string()))
                    .replace("<ShipList>", &list);
                add(
                    self.bk("BridgeInterceptorsCallOffAll"),
                    false,
                    Bridge::CallOffAll,
                );
                for x in ids {
                    add(
                        self.bk("BridgeInterceptorsCallOffShip")
                            .replace("<Ship>", &yellow(&self.full_ship_name(x))),
                        false,
                        Bridge::CallOffShip(x),
                    );
                }
                add(
                    self.bk("BridgeInterceptorsCallOffCancel"),
                    false,
                    Bridge::Interceptors,
                );
            }
            Bridge::DurationAsk => {
                t.text = self
                    .bk("BridgeInterceptorsDurationChoose")
                    .replace(
                        "<Duration>",
                        &yellow(&c.passes_with(&self.rules.balance.swarm).to_string()),
                    )
                    .replace(
                        "<DeployCost>",
                        &yellow(&c.deploy_cost_with(&self.rules.balance.swarm).to_string()),
                    )
                    .replace(
                        "<DurationMin>",
                        &yellow(&self.rules.balance.swarm.pass_min.to_string()),
                    )
                    .replace(
                        "<DurationMax>",
                        &yellow(&self.rules.balance.swarm.pass_max.to_string()),
                    );
                add(
                    self.bk("BridgeInterceptorsDurationMore"),
                    c.passes_with(&self.rules.balance.swarm) >= self.rules.balance.swarm.pass_max,
                    Bridge::DurationMore,
                );
                add(
                    self.bk("BridgeInterceptorsDurationLess"),
                    c.passes_with(&self.rules.balance.swarm) <= self.rules.balance.swarm.pass_min,
                    Bridge::DurationLess,
                );
                add(
                    self.bk("BridgeInterceptorsDurationDone"),
                    false,
                    Bridge::Interceptors,
                );
            }
            Bridge::TargetAsk => {
                let ships: Vec<ShipId> = self
                    .ships
                    .listed(s.star)
                    .into_iter()
                    .filter(|x| self.interceptor_reach(s, x) && self.can_target(s, x))
                    .map(|x| x.id)
                    .collect();
                // Тексты окон цели и стратегии — те же ключи, что у ответов, которые их открыли.
                t.text = self.bk("BridgeInterceptorsTargetChangeAsk");
                add(
                    self.bk("BridgeInterceptorsTargetCancelManual"),
                    c.target == 0,
                    Bridge::TargetCancelManual,
                );
                for x in ships {
                    add(
                        self.bk("BridgeInterceptorsTargetShip")
                            .replace("<Ship>", &yellow(&self.full_ship_name(x))),
                        false,
                        Bridge::TargetShip(x),
                    );
                }
                add(
                    self.bk("BridgeInterceptorsTargetCancel"),
                    false,
                    Bridge::Interceptors,
                );
            }
            Bridge::Targeting => {
                t.text = self.bk("BridgeInterceptorsTargeting");
                for (n, key) in STRATEGY_KEYS.iter().enumerate() {
                    let name = self.bk(&format!("BridgeInterceptorsTargetingStrategy{key}"));
                    add(
                        self.bk("BridgeInterceptorsTargetingAttack")
                            .replace("<StrategyName>", &yellow(&name)),
                        false,
                        Bridge::Strategy(n as u8),
                    );
                }
                add(
                    self.bk("BridgeInterceptorsTargetingCancel"),
                    false,
                    Bridge::Interceptors,
                );
            }
            Bridge::Interceptors => {
                t.text = self.bridge_fill(sid, &self.bk("BridgeInterceptorsChooseAction"));
                add(
                    self.bk("BridgeInterceptorsCallOffAsk"),
                    self.swarm_count(sid) == 0,
                    Bridge::CallOffAsk,
                );
                add(
                    self.bk("BridgeInterceptorsDurationChangeAsk"),
                    false,
                    Bridge::DurationAsk,
                );
                add(
                    self.bk("BridgeInterceptorsTargetChangeAsk"),
                    !space || c.energy < c.deploy_cost_with(&self.rules.balance.swarm),
                    Bridge::TargetAsk,
                );
                add(
                    self.bk("BridgeInterceptorsTargeting"),
                    false,
                    Bridge::Targeting,
                );
                add(self.bk("BridgeInterceptorsDone"), false, Bridge::Main);
            }
            _ => {
                t.text = self.bridge_fill(sid, &self.bk("BridgeGreeting"));
                add(
                    self.bk(if c.shields {
                        "BridgeImpulseShieldsOff"
                    } else {
                        "BridgeImpulseShieldsOn"
                    })
                    .replace("<SwitchCost>", &self.rules.balance.swarm.switch.to_string()),
                    c.energy < self.rules.balance.swarm.switch,
                    Bridge::Shields,
                );
                add(
                    self.bk("BridgeBHAsk")
                        .replace("<Cost>", &self.rules.balance.swarm.hole.to_string()),
                    !space || c.energy < self.rules.balance.swarm.hole,
                    Bridge::Hole,
                );
                if c.interceptors {
                    add(
                        self.bk("BridgeInterceptorsAsk"),
                        false,
                        Bridge::Interceptors,
                    );
                }
                add(self.bk("BridgeHelpAsk"), false, Bridge::Help);
                add(self.bk("BridgeExit"), false, Bridge::Exit);
            }
        }
        t.answers = lines;
        t
    }

    fn text_or(&self, key: &str, or: &str) -> String {
        self.lines_opt(key).unwrap_or_else(|| or.to_string())
    }

    /// Дыра флагмана в звезду `star`: вход — по направлению корабля от центра, радиус `max(безопасный + 100,
    /// расстояние + 200)`; выход — угол `Si[0, 359](Г)` от верха по часовой, радиус `Si[1000, 2000](Г)` без сдвига Г; вид 1,
    /// день `N − 190`, без боя аркады; приказ игроку — в эту дыру (скорость не больше 0 — приказа нет, дыра и расход те
    /// же), энергия −600, отложенная цель преследования снята. Разговор мостика закрывается.
    pub(crate) fn bridge_hole(
        &mut self,
        player: PlayerId,
        sid: ShipId,
        star: StarId,
    ) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let c = capital(s).copied().ok_or(Reject::NoBridge)?;
        if flagship(s) == 0 || s.hyper || !open(s) || c.energy < self.rules.balance.swarm.hole {
            return Err(Reject::NoBridge);
        }
        if s.ai.no_jump {
            return Err(Reject::NoJump);
        }
        if !self.stars.contains_key(&star) || star == s.star {
            return Err(Reject::NoStar);
        }
        let here = self.stars.get(&s.star).ok_or(Reject::NoStar)?;
        let (sx, sy) = (s.x, s.y);
        let d = sx.hypot(sy);
        let r = (here.safe_radius + self.rules.balance.swarm.pad)
            .max(d + self.rules.balance.swarm.margin);
        let (ux, uy) = if d > 1e-9 {
            (sx / d, sy / d)
        } else {
            (0.0, -1.0)
        };
        let g = self.ai.rng;
        let si = |a: i32, b: i32| (g % (b - a + 1) as u32) as i32 + a;
        let a = f64::from(si(0, 359)).to_radians();
        let r2 = f64::from(si(
            self.rules.balance.swarm.exit_min,
            self.rules.balance.swarm.exit_max,
        ));
        let id = self
            .ai
            .next_hole
            .max(self.holes.keys().next_back().map_or(1, |x| x + 1));
        self.ai.next_hole = id + 1;
        let (x1, y1) = (ux * r, uy * r);
        self.holes.insert(
            id,
            Hole {
                id,
                star1: s.star,
                x1,
                y1,
                star2: star,
                x2: a.sin() * r2,
                y2: -a.cos() * r2,
                day: self.day as i32 - self.rules.balance.swarm.age,
                kind: 1,
                graph: String::new(),
                map: "SkipAB".into(),
            },
        );
        self.hole_made(id);
        self.follow_targets.remove(&sid);
        let moves = self
            .ships
            .get(&sid)
            .is_some_and(|s| self.day_speed(s) > 0.0);
        let s = self.ships.get_mut(&sid).expect("есть");
        if moves {
            s.order = Order {
                kind: OrderKind::Hole,
                obj: id,
                x: x1,
                y: y1,
                ..Order::none()
            };
        } else {
            s.order.clear();
        }
        if let Some(c) = capital_mut(s) {
            c.energy -= self.rules.balance.swarm.hole;
        }
        self.ai.events.push(crate::aidata::GalaxyEvent {
            kind: "PlayerCreatedStarDestroyerBH".into(),
            day: self.day as i32,
            data: vec![id as i32, self.day as i32 - self.rules.balance.swarm.age],
            texts: Vec::new(),
        });
        self.close_bridge(sid);
        if let Some(p) = self.players.get_mut(&player) {
            p.station = None;
        }
        self.script_log
            .push(format!("флагман {sid}: дыра {id} в звезду {star}"));
        Ok(())
    }

    /// Клавиша `N`: ручная цель перехватчиков щелчком по кораблю.
    /// Проверки — не те, что у строки мостика: только «можно ли целить», расстояние ≤ 1000 и «на
    /// цель сейчас не идут перехватчики»; отношение, обычный космос и круг урона звезды не смотрятся. Цель 0 — щелчок по
    /// пустому месту: ручная цель снимается.
    pub(crate) fn interceptor_target(&mut self, sid: ShipId, target: ShipId) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        capital(s)
            .filter(|c| c.interceptors)
            .ok_or(Reject::NoBridge)?;
        if target != 0 {
            let t = self.ships.get(&target).ok_or(Reject::NoTarget)?;
            self.ship_aimable(s, target)?;
            let far = (t.x - s.x).hypot(t.y - s.y) > self.rules.balance.swarm.range;
            let busy = under_swarm(t);
            // Станция: назначение и «вне дальности» снимают «преследование».
            if (far || !busy) && self.dockable(target) {
                self.follow_targets.remove(&sid);
            }
            if far {
                return Err(Reject::OutOfRange);
            }
            if busy {
                return Err(Reject::NoTarget);
            }
        }
        if let Some(c) = self.ships.get_mut(&sid).and_then(capital_mut) {
            c.target = target;
        }
        Ok(())
    }
}
