//! Штраф за гибель игрока: вариант хозяина партии и спасательная капсула.
//!
//! Гибель как таковая — `death.rs`. Здесь — что меняется по варианту: при гибели ([`World::death_penalty_at_death`]) — обломки варианта 4,
//! капсула, сумма штрафа варианта 3; при воскрешении ([`World::revive`]) — штраф, износ, новый корабль, новый персонаж.
//! Вариант 1 (откат партии к сохранению) исполняет сервер: мир о нём только сообщает ([`World::death_reload`]).
//!
//! Капсула — бесполезный предмет (вид 70) со своим именем: в звезде она лежит в списке предметов для показа и захвата
//! игроками, но не в списке ИИ (`st.ai.items`), поэтому NPC её не видят. Доставка проверяется в конце суток
//! ([`World::capsules_day_end`]).

use crate::model::*;
use serde::{Deserialize, Serialize};

/// Вариант штрафа.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Penalty {
    /// 1 «Игра окончена»: откат партии к последнему сохранению (исполняет сервер).
    Reload,
    #[default]
    Respawn,
    /// 3 «Денежный штраф» и износ.
    Fine,
    /// 4 «Потеря корабля»: корабль новичка, обломки на месте гибели.
    LoseShip,
    /// 5 «Потеря персонажа»: новый рейнджер.
    NewHero,
}

impl Penalty {
    /// Номер настройки 1…5; прочие — 2.
    pub fn from_number(n: u8) -> Self {
        match n {
            1 => Self::Reload,
            3 => Self::Fine,
            4 => Self::LoseShip,
            5 => Self::NewHero,
            _ => Self::Respawn,
        }
    }

    pub fn number(self) -> u8 {
        match self {
            Self::Reload => 1,
            Self::Respawn => 2,
            Self::Fine => 3,
            Self::LoseShip => 4,
            Self::NewHero => 5,
        }
    }
}

/// Действующее правило гибели партии.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeathRule {
    pub penalty: Penalty,
    /// Спасательная капсула: с вариантом 2 — свой пункт настройки, с 3 и 4 — у партий, начатых раньше.
    pub capsule: bool,
    /// Срок автоматического возврата в сутках. Ноль — только спасение товарищем.
    pub capsule_days: u16,
}

impl DeathRule {
    pub fn capsule_on(&self) -> bool {
        self.capsule
            && matches!(
                self.penalty,
                Penalty::Respawn | Penalty::Fine | Penalty::LoseShip
            )
    }
}

/// Погибший игрок ждёт воскрешения: что посчитано при гибели.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pending {
    /// Сумма штрафа варианта 3.
    pub fine: i64,
    /// Номер предмета капсулы; `None` — капсулы нет (вариант без неё, погиб не в космосе, капсула пропала).
    pub capsule: Option<u32>,
    /// Звезда, где остались обломки варианта 4.
    pub wreck: Option<StarId>,
    /// Вариант, по которому игрок погиб: партию могли загрузить с другим, пока он ждал. `None` —
    /// гибель из старого сохранения.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub penalty: Option<Penalty>,
}

/// Что видит погибший (экран гибели): вариант, штраф, где капсула, может ли воскреснуть сам.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeathStatus {
    pub penalty: u8,
    pub fine: i64,
    /// Звезда капсулы и игрок, у которого она в трюме.
    pub capsule: Option<(StarId, Option<PlayerId>)>,
    pub wreck: Option<StarId>,
    /// «Далее» воскрешает (капсулы нет или спасать некому).
    pub can_respawn: bool,
}

/// Остаётся у игрока, потерявшего корабль: предмет с запретом выброса.
fn kept_in_wreck(i: &GearItem) -> bool {
    i.no_drop || i.destroy > 0
}

/// Где сейчас капсула.
enum Spot {
    Space(StarId),
    Ship(ShipId),
}

/// Место воскрешения по доставке капсулы.
#[derive(Clone, Copy)]
enum At {
    Station(ShipId),
    Planet(PlanetId),
}

impl World {
    /// Правило гибели партии — только при создании или загрузке партии.
    pub fn set_death_rule(&mut self, rule: DeathRule) {
        self.death_rule = rule;
    }

    /// Игроки в сети (их задаёт сервер перед проверкой готовности и командами): спасать капсулу может только игрок в
    /// сети. Слепок их не хранит.
    pub fn set_online(&mut self, ids: &[PlayerId]) {
        self.online = ids.to_vec();
        self.exchanges_offline();
    }

    /// Вариант 1: воскрешение — откат партии к сохранению (исполняет сервер).
    pub fn death_reload(&self) -> bool {
        self.death_rule.penalty == Penalty::Reload
    }

    /// То же для игрока `player`: он погиб по варианту 1. Погибшего по другому варианту откат вернул бы к его же экрану
    /// гибели.
    pub fn death_reload_of(&self, player: PlayerId) -> bool {
        (self.players.get(&player)).is_some_and(|p| p.dead.is_some())
            && self.penalty_of(player) == Penalty::Reload
    }

    /// Вариант штрафа погибшего `player` — на день гибели. Старое сохранение его не помнит: обломки значат «Потерю
    /// корабля», иначе — нынешний вариант партии. Погибшему по варианту 1 в партии без него откатываться не к чему.
    fn penalty_of(&self, player: PlayerId) -> Penalty {
        let now = self.death_rule.penalty;
        let pend = self.dead_pending.get(&player);
        match pend.and_then(|d| d.penalty.or(d.wreck.map(|_| Penalty::LoseShip))) {
            Some(Penalty::Reload) if now != Penalty::Reload => Penalty::Respawn,
            Some(p) => p,
            None => now,
        }
    }

    /// Состояние погибшего игрока для экрана гибели; жив — `None`.
    pub fn death_status(&self, player: PlayerId) -> Option<DeathStatus> {
        let p = self.players.get(&player)?;
        p.dead?;
        let pend = self.dead_pending.get(&player).cloned().unwrap_or_default();
        let capsule = pend.capsule.and_then(|id| match self.capsule_spot(id)? {
            Spot::Space(star) => Some((star, None)),
            Spot::Ship(sid) => {
                let s = self.ships.get(&sid)?;
                Some((s.star, s.player))
            }
        });
        Some(DeathStatus {
            penalty: self.penalty_of(player).number(),
            fine: pend.fine,
            capsule,
            wreck: pend.wreck,
            can_respawn: !self.capsule_waiting(player),
        })
    }

    pub fn capsule_camera(&self, player: PlayerId) -> Option<(StarId, f64, f64, Option<ShipId>)> {
        let id = self.dead_pending.get(&player)?.capsule?;
        match self.capsule_spot(id)? {
            Spot::Space(star) => {
                let item = self.stars.get(&star)?.items.iter().find(|i| i.id == id)?;
                Some((star, item.x, item.y, None))
            }
            Spot::Ship(sid) => {
                let s = self.ships.get(&sid)?;
                Some((s.star, s.x, s.y, Some(sid)))
            }
        }
    }

    pub fn capsule_remaining(&self, player: PlayerId) -> Option<u32> {
        self.dead_pending.get(&player)?.capsule?;
        let days = u32::from(self.death_rule.capsule_days);
        let since = self.players.get(&player)?.dead?;
        (days != 0).then(|| since.saturating_add(days).saturating_sub(self.day))
    }

    pub(crate) fn capsule_waiting(&self, player: PlayerId) -> bool {
        let has = self
            .dead_pending
            .get(&player)
            .and_then(|p| p.capsule)
            .is_some_and(|id| self.capsule_spot(id).is_some());
        has && self
            .online
            .iter()
            .any(|q| *q != player && self.players.get(q).is_some_and(|p| p.dead.is_none()))
    }

    /// Номер предмета — капсула какого-то игрока.
    pub(crate) fn is_capsule(&self, item: u32) -> bool {
        self.dead_pending.values().any(|p| p.capsule == Some(item))
    }

    fn capsule_spot(&self, item: u32) -> Option<Spot> {
        if let Some(st) = self
            .stars
            .values()
            .find(|st| st.items.iter().any(|i| i.id == item))
        {
            return Some(Spot::Space(st.id));
        }
        self.ships
            .values()
            .find(|s| s.gear.equipment.iter().any(|i| i.id == item))
            .map(|s| Spot::Ship(s.id))
    }

    /// Гибель корабля игрока по правилу партии (зовётся до переноса к месту воскрешения): сумма штрафа, обломки
    /// варианта 4, капсула; капсулы чужих игроков из трюма погибшего — на месте гибели. `in_space` — погиб в космосе.
    pub(crate) fn death_penalty_at_death(&mut self, sid: ShipId, in_space: bool) {
        let Some(player) = self.players.values().find(|p| p.ship == sid).map(|p| p.id) else {
            return;
        };
        let Some(s) = self.ships.get(&sid) else {
            return;
        };
        let (star, at) = (s.star, (s.x, s.y));
        let rule = self.death_rule;
        let mut pend = Pending {
            penalty: Some(rule.penalty),
            ..Pending::default()
        };
        // Чужие капсулы в трюме — выпадают всегда (в космосе; иначе пропадают — «Далее» у их хозяев).
        let carried: Vec<u32> = s
            .gear
            .equipment
            .iter()
            .filter(|i| self.is_capsule(i.id))
            .map(|i| i.id)
            .collect();
        for id in carried {
            let Some(item) = self.take_gear(sid, id) else {
                continue;
            };
            if in_space {
                self.put_gear_in_space(star, at, item, false);
            }
        }
        match rule.penalty {
            Penalty::Fine => {
                let value: i64 = s_installed_value(self.ships.get(&sid));
                let pct = self.rules.balance.death.fine_percent;
                pend.fine = (value as f64 * pct / 100.0).round() as i64;
            }
            Penalty::LoseShip if in_space => {
                self.wreck(sid, star, at);
                pend.wreck = Some(star);
            }
            _ => {}
        }
        if rule.capsule_on() && in_space {
            pend.capsule = Some(self.drop_capsule(player, star, at));
        }
        self.dead_pending.insert(player, pend);
    }

    /// Вариант 4: снаряжение, артефакты и груз — в космос около точки гибели; предметы с запретом выброса остаются.
    fn wreck(&mut self, sid: ShipId, star: StarId, at: (f64, f64)) {
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let keep = kept_in_wreck;
        let mut out: Vec<GearItem> = Vec::new();
        let (kept, gone): (Vec<GearItem>, Vec<GearItem>) = std::mem::take(&mut s.gear.equipment)
            .into_iter()
            .partition(keep);
        s.gear.equipment = kept;
        out.extend(gone);
        let (kept, gone): (Vec<GearItem>, Vec<GearItem>) = std::mem::take(&mut s.gear.artifacts)
            .into_iter()
            .partition(keep);
        s.gear.artifacts = kept;
        out.extend(gone);
        let goods: Vec<(u8, u32, i32)> =
            s.ai.cargo
                .iter()
                .enumerate()
                .filter(|(_, c)| c.count > 0)
                .map(|(k, c)| (k as u8, c.count, crate::death::drop_price(c, c.count)))
                .collect();
        for c in s.ai.cargo.iter_mut() {
            *c = CargoSlot::default();
        }
        s.gear.cargo = 0;
        for it in out {
            self.put_gear_in_space(star, at, it, true);
        }
        for (kind, count, cost) in goods {
            self.put_goods_in_space(star, at, kind, count, cost);
        }
    }

    /// Капсула игрока `player` в звезде `star` около точки `at`: номер предмета. Погиб в жаре звезды — капсула выпадает
    /// за радиусом урона;
    /// обломки горят, как всякий выпавший предмет.
    fn drop_capsule(&mut self, player: PlayerId, star: StarId, at: (f64, f64)) -> u32 {
        let id = self.take_item_id();
        let at = self.clear_of_heat(star, at);
        let name = self
            .players
            .get(&player)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        // Картинка — первого бесполезного предмета таблицы.
        let block = self
            .rules
            .quests
            .useless
            .keys()
            .next()
            .cloned()
            .unwrap_or_default();
        let item = GearItem {
            kind: crate::item_look::USELESS,
            size: self.rules.balance.death.capsule_size,
            condition: 100.0,
            id,
            name: block,
            custom_name: format!("Спасательная капсула: {name}"),
            // Шрифт игры не рисует «—»: без длинного тире.
            text: format!(
                "Спасательная капсула с пилотом {name}. Доставьте её на обитаемую планету или станцию, и пилот \
                 вернётся в строй."
            ),
            ..GearItem::default()
        };
        self.put_gear_in_space(star, at, item, false);
        id
    }

    /// Точка `at` звезды `star`, отодвинутая от звезды так, чтобы разлёт [`World::scatter`] (до 200) не завёл предмет
    /// в радиус урона (с запасом 50); вне радиуса — как есть.
    fn clear_of_heat(&self, star: StarId, at: (f64, f64)) -> (f64, f64) {
        let r = self.stars.get(&star).map_or(0.0, |st| st.damage_radius);
        if r <= 0.0 {
            return at;
        }
        let need = r + self.rules.balance.founding.safe;
        let d = at.0.hypot(at.1);
        if d >= need {
            return at;
        }
        if d < 1e-6 {
            return (0.0, -need);
        }
        (at.0 / d * need, at.1 / d * need)
    }

    /// Предмет — в звезду около точки `at` (разлёт 100…200 по зерну звезды, суткам и номеру). `npc` — видят ли его NPC
    /// (капсулу — нет).
    fn put_gear_in_space(&mut self, star: StarId, at: (f64, f64), item: GearItem, npc: bool) {
        let to = self.scatter(star, at, item.id);
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        let stack = crate::countables::is_stack(item.kind);
        let count = if stack { item.stack_n() } else { 1 };
        if npc {
            st.ai.items.push(crate::aidata::AiItem {
                id: item.id,
                kind: item.kind,
                x: to.0,
                y: to.1,
                size: item.size,
                price: item.price,
                count,
            });
        }
        st.items.push(crate::look::SpaceItem {
            id: item.id,
            kind: item.kind,
            x: to.0,
            y: to.1,
            size: item.size,
            owner: item.owner,
            count,
            flag: item.space_flag(),
            dom_series: item.dom_series,
            config_name: item.name.clone(),
            ..Default::default()
        });
        self.packed_master(&item, 0);
        self.ai.space_gear.insert(item.id, item);
    }

    /// Товар `kind` числом `count` (стоимость остатка `cost`, как у выпавшего в бою) — в звезду около точки `at`.
    fn put_goods_in_space(
        &mut self,
        star: StarId,
        at: (f64, f64),
        kind: u8,
        count: u32,
        cost: i32,
    ) {
        let id = self.take_item_id();
        let to = self.scatter(star, at, id);
        let Some(st) = self.stars.get_mut(&star) else {
            return;
        };
        let size = i32::try_from(count).unwrap_or(i32::MAX);
        st.ai.items.push(crate::aidata::AiItem {
            id,
            kind,
            x: to.0,
            y: to.1,
            size,
            price: cost,
            count: size,
        });
        st.items.push(crate::look::SpaceItem {
            id,
            kind,
            x: to.0,
            y: to.1,
            size,
            count: size,
            ..Default::default()
        });
    }

    fn scatter(&self, star: StarId, at: (f64, f64), id: u32) -> (f64, f64) {
        let seed = self
            .stars
            .get(&star)
            .map_or(0, |st| st.seed as u32)
            .wrapping_mul(self.day.max(1))
            .wrapping_mul(id | 1);
        let a = f64::from(seed % 361).to_radians();
        let r = self.rules.balance.founding.radius
            + f64::from((seed / 361) % self.rules.balance.founding.scatter);
        (at.0 + a.sin() * r, at.1 - a.cos() * r)
    }

    /// Снять предмет `id` со списков корабля (снаряжение, затем артефакты).
    fn take_gear(&mut self, sid: ShipId, id: u32) -> Option<GearItem> {
        let s = self.ships.get_mut(&sid)?;
        if let Some(i) = s.gear.equipment.iter().position(|x| x.id == id) {
            return Some(s.gear.equipment.remove(i));
        }
        let i = s.gear.artifacts.iter().position(|x| x.id == id)?;
        Some(s.gear.artifacts.remove(i))
    }

    /// «Далее» на экране гибели: капсулу ещё везут — отказ; иначе воскрешение на месте, куда корабль перенесён при
    /// гибели, со штрафом варианта.
    pub(crate) fn respawn_with_rule(&mut self, player: PlayerId) -> Result<(), crate::Reject> {
        if self.capsule_waiting(player) {
            return Err(crate::Reject::WaitCapsule);
        }
        // Капсула больше не нужна: убрать её из мира, где бы она ни была.
        if let Some(id) = self.dead_pending.get(&player).and_then(|p| p.capsule) {
            self.remove_capsule(id);
        }
        self.revive(player);
        Ok(())
    }

    fn remove_capsule(&mut self, id: u32) {
        for st in self.stars.values_mut() {
            st.items.retain(|i| i.id != id);
            st.ai.items.retain(|i| i.id != id);
        }
        self.stop_flight(id);
        let holder = self
            .ships
            .values()
            .find(|s| s.gear.equipment.iter().any(|i| i.id == id))
            .map(|s| s.id);
        if let Some(sid) = holder {
            self.take_gear(sid, id);
            self.refresh(sid);
        }
        self.ai.space_gear.remove(&id);
    }

    /// Воскрешение со штрафом варианта; корабль уже на месте воскрешения.
    pub(crate) fn revive(&mut self, player: PlayerId) {
        let Some(sid) = self.players.get(&player).map(|p| p.ship) else {
            return;
        };
        let penalty = self.penalty_of(player);
        let pend = self.dead_pending.remove(&player).unwrap_or_default();
        if let Some(p) = self.players.get_mut(&player) {
            p.dead = None;
            // Разговор станции или правительства, начатый до гибели, кончился: вход у той же станции иначе ждал бы его
            // продолжения, а не начинал новый.
            (p.station, p.talk, p.prison_offer) = (None, None, None);
            (p.war_landing, p.surrender_on) = (None, None);
        }
        match penalty {
            Penalty::Fine => {
                self.charge_player(player, pend.fine);
                let wear = self.rules.balance.death.wear;
                if let Some(s) = self.ships.get_mut(&sid) {
                    let hull = crate::shipcmd::own_hull(&s.gear.equipment);
                    for i in (s.gear.equipment.iter_mut()).filter(|i| in_use(i, hull)) {
                        i.condition = i.condition.min(wear);
                    }
                }
            }
            Penalty::LoseShip => self.newbie_ship(sid, true),
            Penalty::NewHero => self.new_hero(player, sid),
            Penalty::Reload | Penalty::Respawn => {}
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            // «К уничтожению» исполнено гибелью: корабль игрока остаётся в мире, и признак губил бы его каждые сутки. Код
            // дня мода мог поставить его и после гибели.
            s.ai.to_destroy = false;
            let hull = |i: &&mut crate::GearItem| i.kind == crate::speed::HULL;
            if let Some(h) = s.gear.equipment.iter_mut().find(hull) {
                h.hp = h.size;
            }
        }
        self.refresh(sid);
        self.normalize_places(sid);
    }

    fn newbie_kit(&mut self, race: u8) -> Vec<crate::GearItem> {
        use crate::ai::shop::OFFER_WEAPON;
        use crate::ai::view::{HOOK, RADAR, View};
        use crate::speed::{ENGINE, HULL, TANK};
        let id = self.take_item_id();
        let ranger = crate::newgame_start::HULL_RANGER;
        let hull = crate::birth::hull_item(&View::new(self), ranger, 1, 250, race, -1, id);
        let mut kit = vec![hull];
        // Мир без таблиц магазина (тесты) предмета не соберёт: двигатель и бак — из заготовки.
        let mut spare =
            crate::cmd::starter_gear(&self.rules.balance, &mut self.ai.next_item_id).equipment;
        spare.retain(|i| i.kind != HULL);
        for (kind, weapon, size) in [
            (ENGINE, 0, 60),
            (TANK, 0, 40),
            (RADAR, 0, 45),
            (HOOK, 0, 60),
            (OFFER_WEAPON, 1, 30),
        ] {
            let id = self.take_item_id();
            let it = crate::birth::gear(&View::new(self), kind, weapon, 1, size, race, id);
            let it = Some(it).filter(|i| i.id == id);
            kit.extend(it.or_else(|| spare.iter().find(|i| i.kind == kind).cloned()));
        }
        kit
    }

    /// Корабль новичка вместо снаряжения корабля `sid` ([`Self::newbie_kit`]); `keep_pilot` —
    /// здоровье пилота, знание техники и предметы с запретом выброса сохраняются. Остальное пропало: в космосе —
    /// обломками ([`World::wreck`]), на планете, станции и в гипере — вместе с кораблём.
    fn newbie_ship(&mut self, sid: ShipId, keep_pilot: bool) {
        let Some(race) = self.ships.get(&sid).map(|s| s.race) else {
            return;
        };
        let race = usize::try_from(race).unwrap_or(0) % crate::cmd::RACES.len();
        let mut gear = Gear {
            equipment: self.newbie_kit(race as u8),
            health: vec![0.0; 24],
            ..Gear::default()
        };
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let old = std::mem::take(&mut s.gear).into_owned();
        let mut lost = Vec::new();
        if keep_pilot {
            gear.health = old.health;
            gear.tech_knowledge = old.tech_knowledge;
            gear.bonuses = old.bonuses;
            // Защищённый корпус — запасной, после нового корпуса новичка.
            for (items, hold) in [
                (old.equipment, &mut gear.equipment),
                (old.artifacts, &mut gear.artifacts),
            ] {
                for mut i in items {
                    if kept_in_wreck(&i) {
                        i.installed = false;
                        i.target = (0, 0);
                        if let Some(c) = &mut i.capital {
                            c.target = 0;
                        }
                        hold.push(i);
                    } else {
                        lost.push(i);
                    }
                }
            }
        } else {
            lost.extend(old.equipment.into_iter().chain(old.artifacts));
        }
        for c in s.ai.cargo.iter_mut() {
            *c = CargoSlot::default();
        }
        let hold = gear.equipment.iter().skip(1).chain(&gear.artifacts);
        let weight = self.newbie_hull(gear.equipment[0].size, hold.map(|i| i.size).sum());
        (gear.equipment[0].size, gear.equipment[0].hp) = (weight, weight);
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        s.gear = gear.into();
        s.graph = format!("Ship.{}.Ranger", crate::cmd::RACES[race]);
        Self::sync_hull_look(s);
        let speed = self.formula_speed(&self.ships[&sid]);
        if let Some(s) = self.ships.get_mut(&sid) {
            s.speed = speed;
        }
        // Пропавшее с кораблём уничтожено: событие 40.
        for it in &lost {
            self.drone_lost(it.id);
            self.destroyed_gear(it);
        }
    }

    /// Вариант 5: новый рейнджер на том же месте — корабль новичка, данные пилота с нуля, отношения к нему — по таблице
    /// рас, деньги стартовые (при общей казне — без изменения). Имя, портрет и настройки управления — игрока, а не
    /// персонажа: они прежние.
    fn new_hero(&mut self, player: PlayerId, sid: ShipId) {
        self.newbie_ship(sid, false);
        let start = self.start_money() as u32;
        let private = self.private_treasury;
        let day = self.day as i32;
        // Новый персонаж рождается сегодня — как вошедший новичок.
        let born = self.day;
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        let money = s.ai.money;
        let relations = std::mem::take(&mut s.ai.relations);
        s.ai = crate::aidata::AiShip {
            money: if private { start } else { money },
            invest_days: [self.rules.balance.founding.investment; 12],
            war_op_day: self.rules.balance.founding.war,
            policies: [day, 0, 0, 0],
            health: crate::health::Health {
                immunity: self.rules.balance.founding.immunity,
                ..Default::default()
            },
            relations,
            birth_day: born,
            nation_days: Some(Vec::new()),
            // Карьеры вошедшего новичка: торговец. С нулевыми продажи не давали опыта.
            career: [100, 0, 0],
            face: s.ai.face,
            pilot_settings: s.ai.pilot_settings,
            ..Default::default()
        };
        if private && let Some(p) = self.players.get_mut(&player) {
            p.wallet_rest = 0;
            p.money_seen = start;
        }
        self.reset_relations(sid);
        let standing = self.ships.get(&sid).and_then(|s| self.standing_of(s));
        if let (Some(v), Some(s)) = (standing, self.ships.get_mut(&sid)) {
            s.ai.standing = v;
        }
    }

    /// Отношения к рейнджеру `sid` и его собственные — по таблице рас, как у только что вошедшего.
    fn reset_relations(&mut self, sid: ShipId) {
        let Some(k) = self.ai.ranger_ids.iter().position(|&r| r == sid) else {
            return;
        };
        let Some(race) = self.ships.get(&sid).map(|s| s.race) else {
            return;
        };
        for p in self.planets.values_mut() {
            if let Some(r) = p.ai.relations.get_mut(k) {
                *r = self.rules.balance.relations.between(p.race, race);
            }
        }
        let own: Vec<u8> = self
            .ai
            .ranger_ids
            .iter()
            .map(|j| match self.ships.get(j) {
                _ if *j == sid => 100,
                Some(r) => self.rules.balance.relations.between(race, r.race),
                None => 0,
            })
            .collect();
        for s in self.ships.values_mut() {
            if s.id != sid
                && crate::party::keeps_relations(s)
                && let Some(r) = s.ai.relations.get_mut(k)
            {
                *r = self.rules.balance.relations.between(s.race, race);
            }
        }
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.relations = own;
        }
    }

    /// Списать `amount` у игрока: общая казна или его кошелёк; долг допускается.
    pub(crate) fn charge_player(&mut self, player: PlayerId, amount: i64) {
        if amount <= 0 {
            return;
        }
        self.settle_accounts();
        let wallet = |t: i64| u32::try_from(t.max(0)).unwrap_or(u32::MAX);
        if self.private_treasury {
            let Some(p) = self.players.get(&player) else {
                return;
            };
            let (sid, rest) = (p.ship, p.wallet_rest);
            let Some(s) = self.ships.get_mut(&sid) else {
                return;
            };
            let balance = i64::from(s.ai.money) + rest - amount;
            s.ai.money = wallet(balance);
            let money = s.ai.money;
            if let Some(p) = self.players.get_mut(&player) {
                p.wallet_rest = balance - i64::from(money);
                p.money_seen = money;
            }
            return;
        }
        let t = self.treasury.unwrap_or(0) - amount;
        self.treasury = Some(t);
        let money = wallet(t);
        for p in self.players.values_mut() {
            if let Some(s) = self.ships.get_mut(&p.ship) {
                s.ai.money = money;
                p.money_seen = money;
            }
        }
    }

    /// Конец суток: доставка капсул (носитель-игрок сел на обитаемую планету коалиции или пристыкован к станции —
    /// погибший воскресает там же), пропавшие капсулы снимаются (погибший воскреснет по «Далее»); капсулы, попавшие в
    /// список ИИ (выброс игроком), из него убираются.
    pub(crate) fn capsules_day_end(&mut self) {
        let waiting: Vec<(PlayerId, u32)> = self
            .dead_pending
            .iter()
            .filter_map(|(p, d)| d.capsule.map(|c| (*p, c)))
            .collect();
        for (player, id) in waiting {
            for st in self.stars.values_mut() {
                st.ai.items.retain(|i| i.id != id);
            }
            match self.capsule_spot(id) {
                None => {
                    if let Some(d) = self.dead_pending.get_mut(&player) {
                        d.capsule = None;
                    }
                }
                Some(spot) => {
                    let delivered = match spot {
                        Spot::Ship(carrier) => self.delivery_place(carrier),
                        Spot::Space(_) => None,
                    };
                    if delivered.is_none() && self.capsule_remaining(player) != Some(0) {
                        continue;
                    }
                    self.remove_capsule(id);
                    if let Some(at) = delivered {
                        self.move_to(player, at);
                    }
                    self.revive(player);
                }
            }
        }
    }

    /// Носитель-игрок на обитаемой планете коалиции или у станции.
    fn delivery_place(&self, carrier: ShipId) -> Option<At> {
        let s = self.ships.get(&carrier)?;
        if !self.is_player_ship(s) {
            return None;
        }
        if let Some(st) = s.docked
            && self.ships.get(&st).is_some_and(|x| x.is_station())
        {
            return Some(At::Station(st));
        }
        let p = self.planets.get(&s.planet?)?;
        ((0..=4).contains(&p.owner) && !p.no_landing).then_some(At::Planet(p.id))
    }

    /// Корабль игрока — к месту доставки капсулы.
    fn move_to(&mut self, player: PlayerId, at: At) {
        let Some(sid) = self.players.get(&player).map(|p| p.ship) else {
            return;
        };
        let pos = match at {
            At::Station(st) => self.ships.get(&st).map(|x| (x.star, x.x, x.y)),
            At::Planet(p) => self.planets.get(&p).map(|x| (x.star, 0.0, 0.0)),
        };
        let (Some((star, x, y)), Some(s)) = (pos, self.ships.get_mut(&sid)) else {
            return;
        };
        s.star = star;
        s.order = Order::none();
        s.hyper = false;
        match at {
            At::Station(st) => {
                s.docked = Some(st);
                s.planet = None;
                (s.x, s.y) = (x, y);
            }
            At::Planet(p) => {
                s.planet = Some(p);
                s.docked = None;
            }
        }
    }
}

/// Надето или свой корпус `hull`: у корпуса из магазина флага «надет» нет.
fn in_use(i: &crate::GearItem, hull: Option<u32>) -> bool {
    i.installed || Some(i.id) == hull
}

/// Цена надетого снаряжения с корпусом.
fn s_installed_value(s: Option<&Ship>) -> i64 {
    s.map_or(0, |s| {
        let hull = crate::shipcmd::own_hull(&s.gear.equipment);
        (s.gear.equipment.iter())
            .filter(|i| in_use(i, hull))
            .map(|i| i64::from(i.price))
            .sum()
    })
}
