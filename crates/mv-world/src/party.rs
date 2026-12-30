//! Общая казна партии.
//!
//! Деньги — один счётчик на партию, репутация — у каждого своя. Казна начинается с денег корабля первого вошедшего
//! игрока; следующие свои деньги в казну не вносят, их кошелёк — казна. Сведение — дельтами: у игрока запомнены деньги
//! корабля на прошлом сведении; после каждой команды игрока и в конце суток казна += Σ (деньги − запомненные) по
//! игрокам в порядке ID, затем у каждого корабля игрока деньги := max(казна, 0) и запоминаются. Две траты «сразу» сверх
//! казны уводят её в долг: кошельки показывают 0, пока доход не погасит долг. Мир NPC не меняется.

use crate::model::*;

/// У корабля есть список отношений к рейнджерам: виды 1 (рейнджер), 2 (транспорт), 3 (пират), станции 6…13.
pub(crate) fn keeps_relations(s: &Ship) -> bool {
    matches!(s.ship_type, 1..=3 | 6..=13)
}

/// Отпечаток сообщения для команд по месту в списке: FNV-1a по виду и тексту — как `mv_proto::message_ident`.
pub fn message_ident(m: &crate::aidata::Message) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    let bytes = [m.kind].into_iter().chain(m.text.bytes());
    for b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h.max(1)
}

impl World {
    /// Заведение рейнджера-игрока, вошедшего новым кораблём: основной шаг по расам, пп. 2–5 — планетам `ОВ[раса планеты][раса пилота]`, рейнджер — в конец
    /// списка рейнджеров, кораблям видов 1…3 и станциям `ОВ[раса пилота корабля][раса пилота]`, свой список
    /// `ОВ[раса пилота][раса пилота рейнджера j]`, себе 100. Флаг «вне рейтинга» не ставится; рейтинг (средний и
    /// наибольший капитал) пересчитывается суточным шагом. ГПСЧ не трогается. Уже в списке — ничего.
    pub(crate) fn register_ranger(&mut self, sid: ShipId) {
        let Some(race) = self.ships.get(&sid).map(|s| s.race) else {
            return;
        };
        if self.ai.ranger_ids.contains(&sid) {
            return;
        }
        for p in self.planets.values_mut() {
            p.ai.relations
                .push(self.rules.balance.relations.between(p.race, race));
        }
        self.ai.ranger_ids.push(sid);
        self.recount_rating();
        for s in self.ships.values_mut() {
            if s.id != sid && keeps_relations(s) {
                s.ai.relations
                    .push(self.rules.balance.relations.between(s.race, race));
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
        if let Some(s) = self.ships.get_mut(&sid) {
            s.ai.relations = own;
        }
    }

    /// «Поднять навык» `skill`: базовый уровень `b < 6`, свободный опыт ≥ цены уровня `b + 1`;
    /// торговля, обаяние, лидерство — только у обычного корабля (не станции). Базовый +1, свободный опыт −= цена.
    pub(crate) fn raise_skill(&mut self, sid: ShipId, skill: u8) -> Result<(), crate::Reject> {
        use crate::Reject;
        let i = usize::from(skill);
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if i >= 6 || (i >= 3 && s.is_station()) {
            return Err(Reject::NoItem);
        }
        let b = s.ai.skills[i];
        if b >= 6 {
            return Err(Reject::SkillMax);
        }
        let price = i64::from(self.skill_price(i, b + 1));
        if s.ai.free_exp < price {
            return Err(Reject::NoExp);
        }
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        s.ai.skills[i] = b + 1;
        s.ai.free_exp -= price;
        // Все 6 базовых навыков ≥ 6 — `SKILL`.
        if s.ai.skills.iter().take(6).all(|k| *k >= 6) {
            self.ach_once(sid, "SKILL");
        }
        Ok(())
    }

    /// Удалить сообщение игрока: виды 3 (задание) и 9 (склад) не удаляются.
    pub(crate) fn delete_message(&mut self, sid: ShipId, key: &str) -> Result<(), crate::Reject> {
        use crate::Reject;
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let i =
            s.ai.messages
                .iter()
                .position(|m| m.key == key)
                .ok_or(Reject::NoItem)?;
        if matches!(s.ai.messages[i].kind, 3 | 9) {
            return Err(Reject::KeepMessage);
        }
        s.ai.messages.remove(i);
        Ok(())
    }

    /// Номер сообщения: `index`, если там сообщение с ключом `key` (и отпечатком `ident`, если он не 0); иначе (список
    /// сменился посреди хода) — первое с этим ключом, если ключ не пустой, или первое с этим отпечатком.
    fn message_at(
        &self,
        sid: ShipId,
        index: usize,
        key: &str,
        ident: u32,
    ) -> Result<usize, crate::Reject> {
        use crate::Reject;
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let list = &s.ai.messages;
        let same = |m: &crate::aidata::Message| ident == 0 || message_ident(m) == ident;
        if list.get(index).is_some_and(|m| m.key == key && same(m)) {
            return Ok(index);
        }
        if !key.is_empty() {
            return list.iter().position(|m| m.key == key).ok_or(Reject::NoItem);
        }
        if ident == 0 {
            return Err(Reject::NoItem);
        }
        list.iter()
            .position(|m| m.key.is_empty() && message_ident(m) == ident)
            .ok_or(Reject::NoItem)
    }

    /// Удалить сообщение по месту в списке: то, по которому щёлкнули, — и среди
    /// нескольких без ключа. Виды 3 и 9 — `KeepMessage`.
    pub(crate) fn delete_message_at(
        &mut self,
        sid: ShipId,
        index: usize,
        key: &str,
        ident: u32,
    ) -> Result<(), crate::Reject> {
        // Сообщения уже нет — удалять нечего, это не отказ.
        let i = match self.message_at(sid, index, key, ident) {
            Err(crate::Reject::NoItem) => return Ok(()),
            r => r?,
        };
        let s = self.ships.get_mut(&sid).ok_or(crate::Reject::NoPlayer)?;
        if matches!(s.ai.messages[i].kind, 3 | 9) {
            return Err(crate::Reject::KeepMessage);
        }
        s.ai.messages.remove(i);
        Ok(())
    }

    /// Сообщение прочитано — мышь над значком: признак «прочитано»; у вида 6 день сообщения —
    /// текущий. Уже прочитанное не меняется.
    pub(crate) fn read_message(
        &mut self,
        sid: ShipId,
        index: usize,
        key: &str,
        ident: u32,
    ) -> Result<(), crate::Reject> {
        let i = self.message_at(sid, index, key, ident)?;
        let day = self.day as i32;
        let s = self.ships.get_mut(&sid).ok_or(crate::Reject::NoPlayer)?;
        let m = &mut s.ai.messages[i];
        if m.kind == 6 && !m.read {
            m.day = day;
        }
        m.read = true;
        Ok(())
    }

    /// Цена уровня `level` (1…6) навыка `i`.
    pub fn skill_price(&self, i: usize, level: u8) -> i32 {
        const VANILLA: [[i32; 6]; 3] = [
            [2000, 4000, 7500, 14_000, 26_500, 50_000],
            [1600, 3200, 6000, 11_200, 21_200, 40_000],
            [1200, 2400, 4500, 8400, 15_900, 30_000],
        ];
        let at = usize::from(level.clamp(1, 6) - 1);
        self.rules
            .skill_points
            .get(i)
            .and_then(|v| v.get(at))
            .copied()
            .unwrap_or(VANILLA[(i / 2).min(2)][at])
    }

    /// Вошёл игрок `player`: первый открывает казну деньгами своего корабля, следующий получает кошелёк = казна.
    pub(crate) fn party_join(&mut self, player: PlayerId) {
        let Some(sid) = self.players.get(&player).map(|p| p.ship) else {
            return;
        };
        let Some(s) = self.ships.get_mut(&sid) else {
            return;
        };
        if self.private_treasury {
            return;
        }
        match self.treasury {
            None => self.treasury = Some(i64::from(s.ai.money)),
            Some(t) => s.ai.money = wallet(t),
        }
        let money = s.ai.money;
        if let Some(p) = self.players.get_mut(&player) {
            p.money_seen = money;
        }
    }

    /// Только при создании или загрузке партии. Учитываем и отключённых игроков.
    pub fn set_private_treasury(&mut self, private: bool) {
        if private == self.private_treasury {
            return;
        }
        self.private_treasury = private;
        let n = self.players.len() as i64;
        if n == 0 {
            return;
        }
        let total = if private {
            self.treasury.take().unwrap_or_default()
        } else {
            let sum = self
                .players
                .values()
                .map(|p| {
                    let money = self.ships.get(&p.ship).map_or(p.money_seen, |s| s.ai.money);
                    i64::from(money) + p.wallet_rest
                })
                .sum();
            self.treasury = Some(sum);
            sum
        };
        // players — BTreeMap по ID. Остаток, в том числе отрицательный, достаётся первому.
        for (i, p) in self.players.values_mut().enumerate() {
            let balance = if private {
                total / n + if i == 0 { total % n } else { 0 }
            } else {
                total
            };
            let money = wallet(balance);
            p.wallet_rest = if private {
                balance - i64::from(money)
            } else {
                0
            };
            p.money_seen = money;
            if let Some(ship) = self.ships.get_mut(&p.ship) {
                ship.ai.money = money;
            }
        }
    }

    /// Склад партии: общий или личный — корабль видит и берёт только свои
    /// записи; записи и так хранят владельца, при смене они остаются у того, кто сдал. При создании или загрузке
    /// партии; страницы склада перестраиваются, если тексты уже подключены.
    pub fn set_private_storage(&mut self, private: bool) {
        if private == self.private_storage {
            return;
        }
        self.private_storage = private;
        self.merge_stored_goods();
        // Доли склада сменились: номера ячеек — без дыр и повторов, потом страницы.
        self.compact_storage_cells();
        self.rebuild_party_storage();
    }

    /// Личный доход погашает только долг этого игрока. Без долга и переполнения деньги уже на корабле.
    pub(crate) fn settle_accounts(&mut self) {
        if !self.private_treasury {
            self.settle_treasury();
            return;
        }
        for p in self.players.values_mut().filter(|p| p.wallet_rest != 0) {
            if let Some(s) = self.ships.get_mut(&p.ship) {
                let balance = i64::from(s.ai.money) + p.wallet_rest;
                s.ai.money = wallet(balance);
                p.wallet_rest = balance - i64::from(s.ai.money);
            }
        }
    }

    /// Долг игрока: то, чем его доход займётся раньше кошелька. При общей казне — её минус, один на всех.
    pub fn debt_of(&self, player: PlayerId) -> u64 {
        let rest = if self.private_treasury {
            self.players.get(&player).map_or(0, |p| p.wallet_rest)
        } else {
            self.treasury.unwrap_or(0)
        };
        rest.min(0).unsigned_abs()
    }

    /// Сведение казны: дельты денег кораблей игроков с прошлого сведения — в казну, кошельки — по казне.
    pub fn settle_treasury(&mut self) {
        if self.private_treasury {
            return;
        }
        let Some(mut t) = self.treasury else {
            return;
        };
        for p in self.players.values() {
            if let Some(s) = self.ships.get(&p.ship) {
                t += i64::from(s.ai.money) - i64::from(p.money_seen);
            }
        }
        self.treasury = Some(t);
        let money = wallet(t);
        for p in self.players.values_mut() {
            if let Some(s) = self.ships.get_mut(&p.ship) {
                s.ai.money = money;
                p.money_seen = money;
            }
        }
    }
}

/// Кошелёк по казне: долг показывается нулём.
fn wallet(t: i64) -> u32 {
    u32::try_from(t.max(0)).unwrap_or(u32::MAX)
}
