use crate::ai::galaxy::HOLE_GRAPH;
use crate::ai::rng::ShipRng;
use crate::cmd::Reject;
use crate::modal::ScriptUi;
use crate::model::*;

/// Передатчик доминаторов.
pub const ART_TRANSMITTER: u8 = 23;
/// Транклюкатор.
pub const ART_TRANCLUCATOR: u8 = 25;
/// Противоракетный артефакт.
pub const ART_MISSILE_DEF: u8 = 31;
/// «Чёрная дыра» (субпортал).
pub const ART_BLACK_HOLE: u8 = 35;

/// Время полёта, после которого снаряд кончается (`ArtMissileDef`).
const MISSILE_END: i32 = 10_000;

/// Артефакт вида `kind` применяется сервером.
pub fn usable(kind: u8) -> bool {
    matches!(
        kind,
        ART_MISSILE_DEF | ART_BLACK_HOLE | ART_TRANCLUCATOR | ART_TRANSMITTER
    )
}

/// Событие журнала галактики о применении маяка.
const BEACON_EVENT: &str = "PlayerUsesBeacon";

impl World {
    pub(super) fn use_with_hand(
        &mut self,
        sid: ShipId,
        id: u32,
        hand: mv_core::ml::ShipHand,
    ) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        // П. 1: скриптовый текст применения у предмета или артефакта своего корабля.
        let stored = self.stored_here(sid, id);
        if let Some(item) = s
            .gear
            .equipment
            .iter()
            .chain(&s.gear.artifacts)
            .find(|it| it.id == id)
            .or(stored.as_ref())
        {
            if let Some((script, text)) = self.link_use_code(id) {
                self.with_hand(sid, hand, |w| w.run_use_code(sid, id, Some(script), &text));
                return Ok(());
            }
            if let Some(text) = self.on_use_code(item) {
                self.with_hand(sid, hand, |w| w.run_use_code(sid, id, None, &text));
                return Ok(());
            }
        }
        let Some(k) = s.gear.artifacts.iter().position(|a| a.id == id) else {
            if let Some(result) = self.release_stored_drone(sid, id) {
                return result;
            }
            if stored.is_some_and(|it| usable(it.kind)) {
                return Err(Reject::OnlyInSpace);
            }
            let it = self.hold_or_stored(sid, id).ok_or(Reject::NoItem)?;
            return if it.kind == crate::treasure::TREASURE_MAP {
                self.use_treasure_map(sid, id).ok_or(Reject::NoUse)
            } else {
                Err(Reject::NoUse)
            };
        };
        let kind = s.gear.artifacts[k].kind;
        if !usable(kind) {
            return Err(Reject::NoUse);
        }
        if kind == ART_TRANCLUCATOR {
            return self.release_player_drone(sid, id);
        }
        if s.hyper || s.planet.is_some() || s.docked.is_some() {
            return Err(Reject::OnlyInSpace);
        }
        match kind {
            ART_BLACK_HOLE => self.use_black_hole(sid, k),
            ART_MISSILE_DEF => self.use_missile_def(sid),

            ART_TRANSMITTER => {
                // Мод может дополнять вызов маяка кодом до и после него.
                // Отказы по месту и заряду по-прежнему возвращаем отправителю.
                if s.gear.artifacts[k].power >= self.rules.balance.stores.charge
                    && let Some(block) = self.cfg_lang.block("Artefacts.ArtTransmitter.OnUseCode")
                {
                    let code = block.code();
                    if !code.trim().is_empty() && code.trim() != "OnUseCodeTransmitter();" {
                        self.with_hand(sid, hand, |w| w.run_use_code(sid, id, None, &code));
                        return Ok(());
                    }
                }
                return self.use_beacon(sid, k);
            }
            _ => {}
        }
        Ok(())
    }

    /// Сутки маяков игроков: у каждого маяка в артефактах корабля игрока заряд +1.
    pub(crate) fn beacons_day(&mut self) {
        let ships: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        for sid in ships {
            if let Some(s) = self.ships.get_mut(&sid) {
                for a in s
                    .gear
                    .artifacts
                    .iter_mut()
                    .filter(|a| a.kind == ART_TRANSMITTER)
                {
                    a.power = a.power.saturating_add(1);
                }
            }
        }
    }

    fn beacon_penalty(&self, star: StarId) -> i32 {
        let n = i64::from(self.day);
        let mut pen = 0;
        let cfg = &self.rules.balance.stores;
        for e in self.ai.events.iter().rev() {
            let age = n - i64::from(e.day);
            if age > cfg.memory.max(cfg.wait) {
                break;
            }
            if e.kind != BEACON_EVENT {
                continue;
            }
            if age > cfg.memory {
                pen += cfg.any_penalty;
            }
            if age > cfg.wait && e.data.first().copied() == Some(star as i32) {
                pen += cfg.penalty;
            }
        }
        pen
    }

    /// `ArtTransmitter`: заряд < 100 — отказ со сроком `100 − заряд`; иначе штраф `Ш` по журналу галактики
    /// (`PlayerUsesBeacon` в этой звезде 31…90 суток назад — +5), событие в журнал, `ПФ = remap(заряд; 100 → 1,
    /// 1000 → 3)`; кроме звёзд 71 и 72 — обход звёзд по расстоянию: годная — под доминаторами, без битвы и фракции, серия
    /// Келлер или `U ≥ 0,8` при `ПФ ≥ 2`; `Д` — доминаторов видов 1…5 в космосе с приказом «нет» или «лететь», `Д ≤ 1` —
    /// 0, иначе `max(1, Д − I[2, 5])`; каждый из первых `Д`: `U`, при `1 − 0,01·Ш > U` и живом боссе серии — абсолютный
    /// прыжок к игроку; затем `I[10, 12]`, обход кончается при `Отобр > I·ПФ` или `Отобр > 8·ПФ` и `Сила > 8·ПФ`.
    /// Заряд := 0, маяк остаётся. Тяги — генератора корабля игрока.
    pub(crate) fn use_beacon(&mut self, sid: ShipId, k: usize) -> Result<(), Reject> {
        let charge = self.ships[&sid].gear.artifacts[k].power;
        if charge < self.rules.balance.stores.charge {
            return Err(Reject::TransmitterLow(
                (self.rules.balance.stores.charge - charge) as u32,
            ));
        }
        self.fire_beacon(sid, charge);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.gear.artifacts[k].power = 0;
        }
        Ok(())
    }

    /// Удача маяка с зарядом `charge` у корабля `sid`: журнал, штраф и прыжки доминаторов ([`Self::use_beacon`]); заряд
    /// снимает вызвавший.
    pub(crate) fn fire_beacon(&mut self, sid: ShipId, charge: i32) {
        let s = &self.ships[&sid];
        let star = s.star;
        let pen = self.beacon_penalty(star);
        self.ai.events.push(crate::aidata::GalaxyEvent {
            kind: BEACON_EVENT.to_string(),
            day: self.day as i32,
            data: vec![star as i32],
            texts: Vec::new(),
        });
        let pf = crate::speed::lerp_clamped(
            f64::from(charge),
            f64::from(self.rules.balance.stores.charge),
            1.0,
            self.rules.balance.stores.maximum,
            self.rules.balance.stores.scale,
        );
        let mut rng = ShipRng(s.ai.rng);
        let mut jumpers: Vec<ShipId> = Vec::new();
        if star != 71 && star != 72 {
            let v = crate::ai::view::View::new(self);
            // Список расстояний звезды с места 1.
            let order: Vec<StarId> = v
                .stars_by_dist(star)
                .into_iter()
                .filter(|z| *z != star)
                .collect();
            let best = if self.ai.max_strength > 0.0 {
                self.ai.max_strength
            } else {
                1.0
            };
            let alive = |b: usize| {
                let id = self.ai.bosses[b];
                id != 0 && self.ships.contains_key(&id)
            };
            let (mut taken, mut power) = (0u32, 0.0f64);
            for t in order {
                let st = &self.stars[&t];
                if st.ai.control[0] != crate::ai::view::SIDE_DOMINATORS
                    || st.ai.battle
                    || st.ai.faction
                {
                    continue;
                }
                let series = st.ai.control[2];
                // `U` у не-Келлера тянется и при ПФ < 2.
                if series != 1 {
                    let u = rng.unit();
                    if !(pf >= self.rules.balance.stores.strong
                        && u >= self.rules.balance.stores.chance)
                    {
                        continue;
                    }
                }
                let doms: Vec<&Ship> = v
                    .ships_in(t)
                    .iter()
                    .filter_map(|id| v.ship(*id))
                    .filter(|x| {
                        v.in_space(x)
                            && !self.own_script_faction(x.id)
                            && x.look
                                .dominator
                                .is_some_and(|(kind, _)| (1..=5).contains(&kind))
                            && matches!(x.order.kind, OrderKind::None | OrderKind::Fly)
                    })
                    .collect();
                let mut d = doms.len() as i32;
                d = if d <= 1 {
                    0
                } else {
                    (d - rng.int(
                        self.rules.balance.stores.reduce_min,
                        self.rules.balance.stores.reduce_max,
                    ))
                    .max(1)
                };
                for x in doms {
                    if d <= 0 {
                        break;
                    }
                    let ser = x.look.dominator.map_or(0, |(_, c)| c);
                    let u = rng.unit();
                    let boss = match ser {
                        0 => alive(0),
                        1 => alive(1),
                        _ => alive(2),
                    };
                    if 1.0 - f64::from(pen) * 0.01 > u && boss {
                        jumpers.push(x.id);
                    }
                    d -= 1;
                    taken += 1;
                    power += crate::ai::power::strength(&v, x) / best;
                }
                let lim = f64::from(rng.int(
                    self.rules.balance.stores.limit_min,
                    self.rules.balance.stores.limit_max,
                ));
                let tk = f64::from(taken);
                if tk > lim * pf
                    || (tk > self.rules.balance.stores.power * pf
                        && power > self.rules.balance.stores.power * pf)
                {
                    break;
                }
            }
        }
        for id in jumpers {
            crate::ai::galaxy::send_absolute(self, id, star);
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.rng = rng.0;
        }
    }

    pub fn on_use_code(&self, it: &GearItem) -> Option<String> {
        if it.kind == ART_TRANSMITTER {
            return None;
        }
        let root = crate::scripts::events::data_block(it.kind, &it.name)?;
        let key = format!("{root}.OnUseCode");
        if let Some(b) = self.cfg_lang.block(&key) {
            let code = b.code();
            // Штатные вызовы уже обслуживает команда. Составной код мода выполняется целиком.
            if matches!(
                code.trim().trim_end_matches(';'),
                "OnUseCodeTranclucator()" | "OnUseCodeMissileDef()" | "OnUseCodeBlackHole()"
            ) {
                return None;
            }
            return (!code.trim().is_empty()).then_some(code);
        }
        // Старый слепок без подключённого дерева конфигурации.
        let code: String = (0..)
            .map_while(|i| self.ai.texts.get(&format!("{key}.{i}")))
            .map(String::as_str)
            .collect();
        (!code.trim().is_empty()).then_some(code)
    }

    /// Предмет `id` на складе места корабля `sid`; корабль не на месте со складом — `None`.
    pub(crate) fn stored_here(&self, sid: ShipId, id: u32) -> Option<GearItem> {
        let place = self.service_place(sid).ok()?;
        match self.find(sid, id, Some(place))? {
            super::Spot::Store(i) => Some(self.stored_items[i].item.clone()),
            _ => None,
        }
    }

    /// Не надетый или надетый предмет снаряжения корабля `sid`, иначе предмет склада его места.
    pub(crate) fn hold_or_stored(&self, sid: ShipId, id: u32) -> Option<GearItem> {
        self.ships
            .get(&sid)?
            .gear
            .equipment
            .iter()
            .find(|i| i.id == id)
            .cloned()
            .or_else(|| self.stored_here(sid, id))
    }

    /// Текст применения привязки предмета `id`: скрипт и текст; пусто — `None`.
    pub fn link_use_code(&self, id: u32) -> Option<(usize, String)> {
        if id == 0 {
            return None;
        }
        self.ai
            .scripts
            .scripts
            .iter()
            .enumerate()
            .find_map(|(k, r)| {
                r.items
                    .iter()
                    .find(|l| l.id == id)
                    .map(|l| (k, l.use_text.clone()))
            })
            .filter(|(_, t)| !t.trim().is_empty())
    }

    /// Код применения привязки: скрипт привязки — текущий, его `CurShip` — корабль игрока
    /// `sid` ([`World::run_link_code`]); без привязки текущего скрипта нет; `CurItem()` — предмет `id`; ролик `StartVideo` — этому игроку.
    fn run_use_code(&mut self, sid: ShipId, id: u32, script: Option<usize>, text: &str) {
        let code = match mv_script::lang::compile(text) {
            Ok(c) => c,
            Err(e) => {
                self.script_log.push(format!("код применения: {e}"));
                return;
            }
        };
        let user = self
            .players
            .iter()
            .find(|(_, p)| p.ship == sid)
            .map(|(&p, _)| p);
        let old_user = std::mem::replace(&mut self.item_user, user);
        let old_item = self.item_in_use.replace(id);
        let old_speaker = self.script_speaker.replace(sid);
        let ev = self.act_stack.last().map_or(0, |f| f.ev);
        let shown = self.script_ui.len();
        self.act_stack.push(crate::scripts::events::ActFrame {
            ev,
            ship: sid,
            item: id,
            info: 0,
            param: 0,
            o1: mv_script::Value::Dword(0),
            o2: mv_script::Value::Dword(0),
        });
        if let Some(script) = script {
            self.run_link_code(script, &code, sid);
        } else {
            let previous = self.current_script.replace(usize::MAX);
            if let (_, Some(e)) = self.run_loose(&code, &mut Vec::new()) {
                self.script_log.push(format!("код применения: {e}"));
            }
            self.current_script = previous;
        }
        // Итог 1 закрывает экран корабля; с ждущей заявкой и роликом на экране итог не смотрится.
        let close = self.act_stack.pop().is_some_and(|f| f.param == 1);
        let film = (self.script_ui.iter().skip(shown))
            .any(|(s, e)| *s == sid && matches!(e, ScriptUi::ShipFilm { .. }));
        if close
            && !film
            && !self
                .request_owners()
                .into_iter()
                .any(|(o, n)| o == sid && n > 0)
        {
            self.script_ui.push((sid, ScriptUi::ShipClose));
        }
        self.script_speaker = old_speaker;
        self.item_in_use = old_item;
        self.item_user = old_user;
    }

    /// `ArtBlackHole`: артефакт `k` уничтожается; дыра вида 1 — вход на луче от центра звезды через корабль на
    /// расстоянии `max(безопасный радиус + 100, |позиция| + 200)`; выход — в звезду видимого созвездия с квадратом
    /// расстояния до этой звезды в (400; 2 500): первая подходящая — всегда, следующая — при `I[0,100] < 50` (ГПСЧ игрока),
    /// после выбора перебор кончается при `I[0,100] < 20`; нет подходящей — та же звезда. Точка выхода — угол 0…359°,
    /// расстояние 1000…2000. Номер — счётчик дыр, графика `Hole.00`, карта боя пустая, день `N`.
    fn use_black_hole(&mut self, sid: ShipId, k: usize) {
        if self.open_black_hole(sid).is_none() {
            return;
        }
        let used = (self.ships.get_mut(&sid)).map(|s| s.gear.artifacts.remove(k));
        self.refresh(sid);
        // Израсходован — событие 40.
        if let Some(it) = used {
            self.destroyed_gear(&it);
        }
    }

    /// Дыра «Чёрной дыры» у корабля `sid` ([`Self::use_black_hole`]) — её номер; артефакт убирает вызвавший.
    pub(crate) fn open_black_hole(&mut self, sid: ShipId) -> Option<u32> {
        let s = &self.ships[&sid];
        let (star, sx, sy) = (s.star, s.x, s.y);
        let st = self.stars.get(&star)?;
        let len = sx.hypot(sy);
        let d = (st.safe_radius + self.rules.balance.stores.star)
            .max(len + self.rules.balance.stores.ship);
        let (ux, uy) = if len > 0.0 {
            (sx / len, sy / len)
        } else {
            (0.0, -1.0)
        };
        let (x1, y1) = (ux * d, uy * d);
        let (gx, gy) = (st.x, st.y);
        let mut prng = ShipRng(s.ai.rng);
        let mut to = None;
        for (&id, o) in &self.stars {
            let seen = self
                .ai
                .constellations
                .iter()
                .any(|c| c.stars.contains(&id) && self.constellation_open_for(Some(sid), c));
            let d2 = (o.x - gx).powi(2) + (o.y - gy).powi(2);
            if !seen || d2 <= self.rules.balance.stores.min2 || d2 >= self.rules.balance.stores.max2
            {
                continue;
            }
            if to.is_none() || prng.int(0, 100) < self.rules.balance.stores.replace {
                to = Some(id);
                if prng.int(0, 100) < self.rules.balance.stores.stop {
                    break;
                }
            }
        }
        let to = to.unwrap_or(star);
        // Две разовые Si от одного состояния галактики.
        let seed = self.ai.rng;
        let a = f64::from(seed % 360).to_radians();
        let r =
            f64::from(self.rules.balance.stores.distance + seed % self.rules.balance.stores.spread);
        let id = self
            .ai
            .next_hole
            .max(self.holes.keys().next_back().map_or(1, |x| x + 1));
        self.ai.next_hole = id + 1;
        self.holes.insert(
            id,
            Hole {
                id,
                star1: star,
                x1,
                y1,
                star2: to,
                x2: a.sin() * r,
                y2: -a.cos() * r,
                day: self.day as i32,
                kind: 1,
                graph: HOLE_GRAPH.to_string(),
                map: String::new(),
            },
        );
        self.hole_made(id);
        self.ai.events.push(crate::aidata::GalaxyEvent {
            kind: "PlayerUsesSubportal".into(),
            day: self.day as i32,
            data: vec![id as i32],
            texts: Vec::new(),
        });
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.rng = prng.0;
        }
        // Удача закрывает экран корабля по-настоящему: игрок видит карту системы.
        self.script_ui.push((sid, ScriptUi::ShipClose));
        Some(id)
    }

    /// Ангар места принимает дрона игрока, всё сразу: игрок
    /// на планете с владельцем или пристыкован к станции, не на мостике флагмана, очередь его аркадных боёв пуста, в
    /// ангаре есть место.
    pub(crate) fn hangar_takes_drone(&self, sid: ShipId) -> bool {
        let Ok(s) = self.ship_free(sid) else {
            return false;
        };
        let berth = match (s.docked, s.planet) {
            (Some(d), _) => self.ships.get(&d).is_some_and(Ship::is_station),
            (None, Some(p)) => {
                (self.planets.get(&p)).is_some_and(|p| p.owner != crate::econ::OWNER_EMPTY)
            }
            _ => false,
        };
        berth
            && !self.on_bridge(sid)
            && !self.waits_for_arcade(sid)
            && self.drone_hangar_has_room(s)
    }

    /// Игрок на мостике флагмана: место его — станция-двойник, где бы мостик ни открыли.
    fn on_bridge(&self, sid: ShipId) -> bool {
        self.bridge_mode(sid) > 0 && self.bridge_shown(sid)
    }

    /// `ArtTranclucator`: в обычном космосе — дрон рядом, на планете и у станции — в ангар
    /// ([`World::hangar_takes_drone`]); нельзя, в гипере тоже, — [`Reject::NoHangarPlace`], артефакт остаётся.
    pub(crate) fn release_player_drone(&mut self, sid: ShipId, id: u32) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if let Some(k) = s
            .gear
            .artifacts
            .iter()
            .position(|it| it.id == id && it.kind == ART_TRANCLUCATOR)
        {
            if s.in_space() && s.docked.is_none() && !self.on_bridge(sid) {
                self.release_drone(sid, k)
            } else {
                self.release_drone_hangar(sid, k)
            }
        } else {
            self.release_stored_drone(sid, id)
                .unwrap_or(Err(Reject::NoItem))
        }
    }

    /// `ArtMissileDef`: снаряды звезды игрока, пущенные им, кончаются — время полёта 10 000. Артефакт остаётся.
    pub(crate) fn use_missile_def(&mut self, sid: ShipId) {
        let star = self.ships[&sid].star;
        if let Some(st) = self.stars.get_mut(&star) {
            for m in st.missiles.iter_mut().filter(|m| m.owner == sid) {
                m.ticks = MISSILE_END;
            }
        }
    }
}
