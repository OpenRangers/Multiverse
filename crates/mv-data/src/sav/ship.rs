//! Корабли.

use super::Result;
use super::model::*;
use super::walk::Walker;

impl Walker<'_> {
    /// `ship`: `u8` метка и запись корабля по метке.
    pub(super) fn ship(&mut self) -> Result<Ship> {
        let label = self.r.u8()?;
        match label {
            0..=13 | 255 => {}
            _ => return self.r.fail(format!("метка корабля {label}")),
        }
        self.ship_body(Some(label), label)
    }

    /// Запись корабля. `class` — метка, по которой выбираются части (у записи без метки — класс: 5 для дрона,
    /// 6 для служебной станции).
    pub(super) fn ship_body(&mut self, label: Option<u8>, class: u8) -> Result<Ship> {
        if label.is_none() {
            self.c.ships_unlabeled += 1;
        }
        let mut s = self.ship_common()?;
        s.label = label;
        match class {
            0 => {
                // доминатор: вид, серия, день программы, номер программы
                let kind = self.r.u8()?;
                let series = self.r.u8()?;
                s.dom_program = (self.r.i32()?, self.r.u8()?);
                s.dominator = Some((kind, series));
            }
            1 => {
                self.ordinary(&mut s)?;
                s.quests = self.ranger(&mut s)?;
            }
            2 | 4 => {
                self.ordinary(&mut s)?;
                s.sub_kind = self.r.u8()?; // вид транспорта / военного
            }
            3 => {
                self.ordinary(&mut s)?;
                s.prison = self.r.u32()?;
                s.pirate_kind = self.r.u8()?;
                s.pressure = self.r.f32()?;
            }
            5 => s.trancluc = Some(self.trancluc()?),
            6..=13 => s.station = Some(self.station()?),
            255 => {
                self.ordinary(&mut s)?;
                s.quests = self.ranger(&mut s)?;
                s.player = Some(self.player()?);
            }
            _ => return self.r.fail(format!("класс корабля {class}")),
        }
        Ok(s)
    }

    /// Общая часть корабля.
    fn ship_common(&mut self) -> Result<Ship> {
        let mut s = Ship {
            id: self.r.u32()?,
            name: self.r.wstr()?,
            ..Ship::default()
        };
        s.type_key = self.r.wstr()?; // ключ своего названия типа
        s.kind = self.r.u8()?;
        s.owner = self.r.u8()?;
        s.x = self.r.f32()?;
        s.y = self.r.f32()?;
        s.from_star = self.r.id()?;
        s.planet = self.r.id()?;
        s.docked_to = self.r.id()?;
        s.home_planet = self.r.id()?;
        for slot in &mut s.cargo {
            *slot = (self.r.u32()?, self.r.i32()?, self.r.u32()?, self.r.u32()?);
        }
        s.money = self.r.u32()?;
        s.seed = self.r.u32()?;
        s.rng = self.r.u32()?;
        s.birth_day = self.r.u32()?;
        s.face = self.r.i32()?; // портрет
        s.pilot_race = self.r.u8()?;
        s.equipment = self.items16()?;
        s.artifacts = self.items16()?;
        s.drop = self.items16()?;
        // бонусы: вид, значение
        let n = self.r.n16()?;
        for _ in 0..n {
            s.bonuses.push((self.r.u8()?, self.r.i32()?));
        }
        // эффекты боя: вид, сила, id источника
        let n = self.r.n16()?;
        for _ in 0..n {
            s.effects.push((self.r.u8()?, self.r.f32()?, self.r.u32()?));
        }
        // свои справки: тип, описание, три числа, три строки
        let n = self.r.n32()?;
        for _ in 0..n {
            let kind = self.r.wstr()?;
            let desc = self.r.wstr()?;
            let data = [self.r.i32()?, self.r.i32()?, self.r.i32()?];
            let texts = [self.r.wstr()?, self.r.wstr()?, self.r.wstr()?];
            s.infos.push((kind, desc, data, texts));
        }
        s.pickups = self.ids16()?; // что подобрать
        s.dropped = self.ids16()?; // недавно выброшенные
        s.enemy = self.r.id()?;
        s.truce = self.r.id()?;
        s.partner = self.r.id()?;
        if s.partner != 0 {
            s.partner_days = self.r.u32()?;
        }
        s.afterburner = self.r.bool()?;
        s.course = self.r.f32()?;
        s.order.kind = self.r.u8()?;
        s.order.state = self.r.u32()?;
        s.order.obj = self.r.u32()?;
        s.order.x = self.r.f32()?;
        s.order.y = self.r.f32()?;
        s.order_absolute = self.r.bool()?;
        // похищен кланом, дней в доке, абсолютный приказ скрипта, графика доминатора
        s.kidnapped = self.r.bool()?;
        s.days_docked = self.r.i32()?;
        s.script_absolute = self.r.u8()?;
        self.r.skip(1)?;
        s.graph = self.r.wstr()?;
        s.alpha = self.r.u8()?;
        s.hyper = self.r.bool()?;
        s.collision_radius = self.r.f32()?;
        s.relations = self.r.bytes16()?; // отношения к рейнджерам
        let n = self.r.n8()?; // награды
        s.rewards = self.r.take(n)?.to_vec();
        s.to_destroy = self.r.bool()?;
        for k in &mut s.skills {
            *k = self.r.u8()?;
        }
        // запас узлов, опыт, свободный опыт, дней без игрока, деньги (копия), точка маршрута группы
        s.nodes = self.r.u16()?;
        s.exp = self.r.u32()?;
        s.free_exp = self.r.u32()?;
        s.no_player_days = self.r.u16()?;
        self.r.skip(4)?;
        s.group_step = self.r.u16()?;
        for (h, d) in s.health.iter_mut().zip(s.health_days.iter_mut()) {
            *h = self.r.f32()?; // прогресс
            for x in d.iter_mut() {
                *x = self.r.i32()?; // день начала, день конца, применений
            }
        }
        s.last_day = self.r.i32()?; // последний обработанный день
        self.r.skip(4)?; // неразобранное
        // хамелеон игрока: включён, серия, вид, счётчик
        s.chameleon = self.r.bool()?;
        s.chameleon_series = self.r.u8()?;
        s.chameleon_kind = self.r.u8()?;
        self.r.skip(4)?; // «показываемое число»
        // хамелеон по сериям 0…2: раскрыта, заряды
        for i in 0..3 {
            s.chameleon_revealed[i] = self.r.bool()?;
            s.chameleon_charges[i] = self.r.i32()?;
        }
        s.radiation.0 = self.r.f32()?; // облучение: прогресс, день начала, день конца, применений
        for x in s.radiation.1.iter_mut() {
            *x = self.r.i32()?;
        }
        s.tech_knowledge = self.r.u8()?;
        for t in &mut s.trade {
            *t = self.r.i32()?; // торговля: баланс потерь, торговый опыт, доход с контрабанды
        }
        s.rewards_visible = self.r.i32()?;
        // флаги: без дропа, ограничение цели, без разговора, без скана, хамелеон скрипта, договор о дани
        let flags = self.r.take(6)?;
        s.no_drop = flags[0] != 0;
        s.target_limit = flags[1];
        s.no_talk = flags[2] != 0;
        s.no_scan = flags[3] != 0;
        s.script_chameleon = flags[4] != 0;
        s.cargo_pact = flags[5] != 0;
        s.scratches = self.r.u16()?; // попаданий «царапиной»
        // перехватчики: заходов осталось, id источника; при заходах > 0 — графика
        s.swarm = (self.r.i32()?, self.r.u32()?);
        if s.swarm.0 > 0 {
            self.r.skip_wstr()?;
        }
        s.standing = self.r.u8()?; // положение
        s.smooth_speed = self.r.i32()?;
        s.enemy_speed = self.r.i32()?;
        // сглаженные оценки: снаряжение, богатство, доля денег, доля свободного места, чувствительность к цене
        s.smooth_eff = self.r.f32()?;
        s.wealth = self.r.i32()?;
        s.money_share = self.r.f32()?;
        s.free_share = self.r.f32()?;
        s.price_sens = self.r.f32()?;
        Ok(s)
    }

    /// `list16<item>`.
    pub(super) fn items16(&mut self) -> Result<Vec<Item>> {
        let n = self.r.n16()?;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(self.item()?);
        }
        Ok(v)
    }

    /// `list16<ship>`.
    pub(super) fn ships16(&mut self) -> Result<Vec<Ship>> {
        let n = self.r.n16()?;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(self.ship()?);
        }
        Ok(v)
    }

    /// «Обычный» корабль: последняя планета, победы в системе, звание и пиратское звание.
    fn ordinary(&mut self, s: &mut Ship) -> Result<()> {
        // победы 7×i32, победы в системе 4×u16, церемония (id, i32), звание (u8, u16, u8, u32), планета, день дани
        for w in &mut s.wins {
            *w = self.r.i32()?;
        }
        for w in &mut s.system_wins {
            *w = self.r.u16()?;
        }
        s.ceremony_planet = self.r.id()?;
        s.ceremony_stake = self.r.i32()?;
        s.rank = self.r.u8()?;
        s.rank_points = self.r.u16()?;
        s.pirate_rank = self.r.u8()?;
        s.pirate_points = self.r.u32()?;
        s.last_planet = self.r.id()?;
        s.tribute_day = self.r.i32()?;
        Ok(())
    }

    /// Рейнджер: возвращает задания.
    fn ranger(&mut self, s: &mut Ship) -> Result<Vec<Quest>> {
        for c in &mut s.career {
            *c = self.r.u8()?;
        }
        for c in &mut s.advance {
            *c = self.r.u8()?;
        }
        s.preference = self.r.u8()?;
        s.aggression = self.r.u8()?;
        let n = self.r.n16()?;
        let mut quests = Vec::with_capacity(n);
        for _ in 0..n {
            let r = &mut self.r;
            let kind = r.u8()?;
            let number = r.u16()?;
            let deadline = r.i32()?;
            let reward = r.i32()?;
            let planet = r.id()?;
            let target = r.u32()?;
            let done = r.bool()?;
            let text = r.wstr()?;
            let end = r.wstr()?;
            let special = r.wstr()?;
            quests.push(Quest {
                kind,
                number,
                deadline,
                reward,
                planet,
                target,
                done,
                text,
                end,
                special,
            });
        }
        // ожидающие дела (активность карьер), срок тюрьмы, последняя станция, базовые узлы, программы 12×i32, вне рейтинга
        for a in &mut s.activity {
            *a = self.r.u8()?;
        }
        s.prison = self.r.u32()?;
        s.last_station = self.r.id()?;
        s.base_nodes = self.r.i32()?;
        for p in &mut s.programs {
            *p = self.r.i32()?;
        }
        s.unrated = self.r.bool()?;
        Ok(quests)
    }

    /// Транклюкатор.
    fn trancluc(&mut self) -> Result<Trancluc> {
        let mut t = Trancluc {
            master: self.r.u32()?,
            follow: self.r.bool()?,
            seek: self.r.bool()?,
            arrange: self.r.bool()?,
            art_size: self.r.i32()?,
            art_name: self.r.optstr()?,
            ..Trancluc::default()
        };
        for c in &mut t.collect {
            *c = self.r.bool()?;
        }
        for l in &mut t.land {
            *l = self.r.bool()?;
        }
        t.store = self.r.bool()?;
        Ok(t)
    }

    /// Станция.
    fn station(&mut self) -> Result<Station> {
        let shop = self.items16()?;
        let mut market = [MarketSlot::default(); 8];
        for m in &mut market {
            m.count = self.r.i32()?;
            m.price_state = self.r.f32()?;
            m.buy = self.r.i32()?;
            m.sale = self.r.i32()?;
        }
        let age = self.r.i32()?; // возраст переезда
        let fly_to = (self.r.id()?, self.r.i32()?); // лететь к звезде
        let probe = Some(self.satellite_nokind()?);
        // спонсор, спецуслуга, посадка запрещена, режим обновления магазина
        let sponsored = self.r.bool()?;
        let special = self.r.bool()?;
        let no_landing = self.r.bool()?;
        let shop_mode = self.r.u8()?;
        Ok(Station {
            shop,
            market,
            age,
            fly_to,
            probe,
            special,
            sponsored,
            no_landing,
            shop_mode,
        })
    }

    /// Игрок, после частей 9.2–9.4.
    fn player(&mut self) -> Result<Player> {
        // Запреты: в тюрьме, разговор закрыт, скан закрыт.
        let mut p = Player {
            in_prison: self.r.bool()?,
            talk_closed: self.r.bool()?,
            scan_closed: self.r.bool()?,
            ..Player::default()
        };
        p.wins = [self.r.i32()?, self.r.i32()?]; // особые победы: в гипере, дырой
        for k in 0..8 {
            p.dom_wins[k] = self.r.i32()?; // победы над доминаторами по видам
        }
        p.chameleon_logic = [self.r.u8()?, self.r.u8()?, self.r.u8()?];
        let n = self.r.n32()?; // склад
        for _ in 0..n {
            let place_kind = self.r.u8()?;
            let place = self.r.u32()?;
            let cell = self.r.i32()?;
            let item = self.item()?;
            p.storage.push(StorageItem {
                place_kind,
                place,
                cell,
                item,
            });
        }
        p.bank = super::model::Bank {
            debt: self.r.i32()?,
            debt_day: self.r.i32()?,
            overdue: self.r.i32()?,
            deposit: self.r.i32()?,
            deposit_day: self.r.i32()?,
            deposit_days: self.r.i32()?,
            rate: self.r.f32()?,
        };
        for v in p.policies.iter_mut() {
            *v = self.r.i32()?;
        }
        p.route_star = self.r.u32()?;
        for d in p.service_days.iter_mut() {
            *d = self.r.i32()?; // дни услуг станций
        }
        for _ in 0..24 {
            p.sources.push(self.r.wstr()?); // источники эффектов
        }
        p.immunity = self.r.u8()?;
        for v in p.prog_rewards.iter_mut() {
            *v = self.r.i32()?; // награды программ
        }
        p.prog_day = self.r.i32()?; // день последней награды
        p.dom_mass = self.r.i32()?; // масса уничтоженных доминаторов
        let n = self.r.n32()?; // спутники игрока
        for _ in 0..n {
            let s = self.satellite_nokind()?;
            p.satellites.push(s);
        }
        let n = self.r.n32()?; // планетарные бои
        for _ in 0..n {
            let mut rec = [0; 10];
            for x in &mut rec {
                *x = self.r.i32()?;
            }
            p.robots.push(rec);
        }
        p.robot_wins = self.r.i32()?;
        p.robot_day = self.r.i32()?;
        p.robot_reject = self.r.u8()? != 0;
        p.ill_count = self.r.u16()?; // счётчики: болезней, стимуляторов, отсидок, прочие
        p.stim_count = self.r.u16()?;
        p.prison_stays = self.r.u16()?;
        p.cells = self.r.i32()?;
        p.nation_changes = self.r.u16()?;
        p.side_changes = self.r.u16()?;
        p.config_selected = self.r.u8()?;
        let n = self.r.n8()?;
        for _ in 0..n {
            let equipment = self.ids16()?;
            let artifacts = self.ids16()?;
            p.configs.push((equipment, artifacts));
        }
        let n = self.r.n8()?; // пираты-партнёры
        for _ in 0..n {
            p.pirate_partners.push(self.r.u32()?);
        }
        let n = self.r.n8()?; // флаги
        self.r.skip(n)?;
        let n = self.r.n32u()?; // журнал
        for _ in 0..n {
            let day = self.r.i32()?;
            let text = self.r.wstr()?;
            p.journal.push((day, text));
        }
        p.news = self.news_kinds()?;
        self.r.skip(1)?; // ожидающий диалог
        p.no_jump = self.r.u8()? != 0;
        p.true_clan = self.r.u8()? != 0;
        // статистика достижений
        for v in &mut p.ach_stats.0 {
            *v = self.r.u32()?;
        }
        p.ach_stats.1 = self.r.u8()?;
        for v in &mut p.ach_stats.2 {
            *v = self.r.u32()?;
        }
        for e in &mut p.exp_src {
            *e = self.r.i32()?; // опыт по источникам
        }
        p.station_mode = self.r.u8()?;
        let st = self.ship_body(None, 6)?;
        if p.station_mode > 0 {
            p.station_place = Some((self.r.u32()?, self.r.u32()?));
        }
        p.station_text = self.r.wstr()?;
        let n = self.r.n32()?;
        for _ in 0..n {
            p.achievements.push(self.r.wstr()?);
        }
        p.service_station = Some(Box::new(st));
        Ok(p)
    }

    /// `list16<u32>`.
    pub(super) fn ids16(&mut self) -> Result<Vec<u32>> {
        let n = self.r.n16()?;
        (0..n).map(|_| self.r.u32()).collect()
    }

    /// Новости: `list16<u32 id, u32 день, u8 вид, wstr текст>` — (день, вид, номер, текст) записей по порядку.
    pub(super) fn news_kinds(&mut self) -> Result<Vec<(u32, u8, u32, String)>> {
        let n = self.r.n16()?;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            let id = self.r.u32()?;
            let day = self.r.u32()?;
            let kind = self.r.u8()?;
            v.push((day, kind, id, self.r.wstr()?));
        }
        Ok(v)
    }
}
