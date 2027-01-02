//! Клавиши экрана системы как команды мира: форсаж (`F`), подбор предметов
//! (`Num 0`, `Num .`), запомнить цены (`Insert`, правый щелчок по месту), убрать сообщения о ценах (`F11`) и
//! комплектации снаряжения, заметка игрока (кнопка «в журнал» разговора и инфоцентра). Клиент
//! шлёт команду — мир проверяет и меняет корабль игрока.
//!
//! Цель перехватчиков (`N`) и мостик флагмана (`B`) — `flagship.rs`.
//!
//! «Бессмертная техника» сохраняет снаряжение игрока при форсаже и отключает его автоматическое снятие по износу.
//! Записка цен строится по правилам таблицы места. В игре нет активного «особого режима» для Insert.
//! Комплектация сохраняет надетый корпус, после смены вызывает событие 52. Бои аркады проверяет сервер.

use crate::ai::view::{OWNER_PIRATES, View};
use crate::model::*;
use crate::{Command, Reject};

/// Артефакт «форсаж» и его множитель износа двигателя; сам артефакт теряет 3.
const ART_FORSAGE: u8 = 32;
const K_ART_FORSAGE: f64 = 0.5;
const ART_FORSAGE_WEAR: f64 = 3.0;
/// Пределы `W` износа двигателя от форсажа по владельцу двигателя 0…7.
const FORSAGE_WEAR: [(i64, i64); 8] = [
    (18, 22),
    (17, 21),
    (16, 20),
    (14, 17),
    (14, 16),
    (10, 20),
    (14, 20),
    (16, 20),
];
/// Мест в комплектации: оборудование (5 орудий + 7 прочих) и артефакты; комплектаций.
const CONF_EQ: usize = 12;
const CONF_ART: usize = 32;
pub(crate) const CONFIGS: usize = 10;
/// Заметки игрока: байт в одной, сколько их и байт во всех.
const NOTE_MAX: usize = 16 << 10;
const NOTES: usize = 1000;
const NOTES_BYTES: usize = 1 << 20;

impl World {
    /// Команды клавиш (`None` — команда не отсюда).
    pub(crate) fn keys_command(
        &mut self,
        sid: ShipId,
        cmd: &Command,
    ) -> Option<Result<(), Reject>> {
        Some(match *cmd {
            Command::UserNote { ref text, goods } => self.user_note(sid, text, goods),
            Command::Afterburner { on } => {
                let r = self.afterburner_set(sid, on);
                if r.is_ok() {
                    // Код дня скриптов игрока — и по форсажу.
                    self.player_script_days(sid);
                }
                r
            }
            Command::PickupToggle { all } => self.pickup_toggle(sid, all),
            Command::PickupItem { item } => self.pickup_one(sid, item, false),
            Command::PickupFirst { item } => self.pickup_one(sid, item, true),
            Command::RememberPrices { obj } => match self.remember_prices(sid, obj) {
                Ok(0) => Err(Reject::NotNeeded),
                Ok(_) => Ok(()),
                Err(e) => Err(e),
            },
            Command::ClearGoodsMessages => self.clear_goods_messages(sid),
            Command::ComplSave { k, hand } => self.config_save_hand(sid, usize::from(k), hand),
            Command::ComplPick { k, install, hand } => {
                self.config_pick_hand(sid, usize::from(k), install, hand)
            }
            _ => return None,
        })
    }

    /// `F`: в обычном космосе; включить — есть место форсажа и двигатель годен (надет, цел и по технологии). Признак форсажа, пересчёт
    /// скорости.
    fn afterburner_set(&mut self, sid: ShipId, on: bool) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        // Выключить можно всегда.
        if on {
            if s.hyper {
                return Err(Reject::InHyper);
            }
            if s.planet.is_some() || s.docked.is_some() {
                return Err(Reject::Landed);
            }
            if !crate::shopdata::forsage_slot(self, s) {
                return Err(Reject::NoSlot);
            }
            let engine = s.gear.equipment.iter().any(|i| {
                i.kind == crate::speed::ENGINE
                    && i.installed
                    && !i.broken
                    && self.usable_by_tech(s, i)
            });
            if !engine {
                return Err(Reject::Broken);
            }
        }
        if s.afterburner == on {
            return Err(Reject::NotNeeded);
        }
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        s.afterburner = on;
        s.ai.speed_recalc = true;
        // Путь приказа и число суток — сразу с новой скоростью.
        self.refresh_without_slots(sid);
        Ok(())
    }

    /// Износ двигателя от форсажа в начале движения звезды: у кораблей
    /// `ids` с признаком форсажа, годным надетым двигателем и местом форсажа. `W = мин + (N mod (макс − мин +
    /// 1))` по владельцу двигателя и номеру суток `N` (ГПСЧ не тянется), за `n` работающих артефактов «форсаж» —
    /// `Round(W · kArtForsage^n)`; дальше общее правило износа (сложность, здоровье,
    /// техника, хрупкость предмета). Ниже 0 — сломан. Первый
    /// в списке надетый артефакт «форсаж» теряет 3 по тому же правилу, прочие целы.
    pub(crate) fn afterburner_wear(&mut self, ids: &[ShipId]) {
        let n = i64::from(self.day);
        for &id in ids {
            let Some(s) = self.ships.get(&id) else {
                continue;
            };
            // Где бы корабль ни был: севший в сутки включения рейнджер теряет двигатель и на планете.
            if !s.afterburner || (s.player.is_some() && self.cheat_immortal_tech()) {
                continue;
            }
            let eq = &s.gear.equipment;
            let Some(ei) = eq
                .iter()
                .position(|i| i.kind == crate::speed::ENGINE && i.installed && !i.broken)
            else {
                continue;
            };
            if !crate::shopdata::forsage_slot(self, s) {
                continue;
            }
            // Надетые артефакты «форсаж» (и свои артефакты мода с общим действием, `SharedEffect`).
            let al = &s.gear.artifacts;
            let arts: Vec<usize> = (0..al.len())
                .filter(|&i| self.art_acts(&al[i], ART_FORSAGE) && al[i].installed)
                .collect();
            let (lo, hi) = FORSAGE_WEAR[usize::from(eq[ei].owner.min(7))];
            let mut w = (lo + n.rem_euclid(hi - lo + 1)) as f64;
            // Усиленный артефакт: `kArtForsage + kArtForsageEx`.
            let kf = if arts.is_empty() {
                K_ART_FORSAGE
            } else {
                self.artifact_factor(
                    s,
                    32,
                    ("kArtForsage", K_ART_FORSAGE),
                    ("kArtForsageEx", -0.25),
                )
            };
            // Множитель — за каждый работающий, округление одно, в конце.
            if !arts.is_empty() {
                for _ in arts.iter().filter(|&&i| !al[i].broken) {
                    w *= kf;
                }
                w = w.round_ties_even();
            }
            let Some(d) = self.battle_wear_x(s, false, ei, w) else {
                continue;
            };
            let mut loss = vec![(false, ei, eq[ei].id, d)];
            // Сам изнашивается только первый в списке, даже сломанный.
            if let Some(&i) = arts.first()
                && let Some(d) = self.battle_wear_x(s, true, i, ART_FORSAGE_WEAR)
            {
                loss.push((true, i, al[i].id, d));
            }
            for (art, i, item, d) in loss {
                // Событие скрипта `OnReduceEqForsage`; код мог убрать предмет.
                let d = self
                    .wear_event(id, crate::scripts::events::ON_REDUCE_EQ_FORSAGE, item, d)
                    .max(0.0);
                let Some(it) = self.ships.get_mut(&id).and_then(|s| {
                    let list = if art {
                        &mut s.gear.artifacts
                    } else {
                        &mut s.gear.equipment
                    };
                    crate::wear::item_at(list, i, item)
                }) else {
                    continue;
                };
                it.condition -= d;
                if it.condition < 0.0 {
                    it.condition = 0.0;
                    it.broken = true;
                }
                // Свой артефакт мода без износа при каждом износе снова целый.
                if it.kind == 9 {
                    it.condition = 100.0;
                    it.broken = false;
                }
            }
        }
    }

    /// Сутки форсажа игроков: надетый двигатель не выше `ForsageDeactivatePercent` — признак снимается; двигатель не надет — признак остаётся. Итог — корабли, у
    /// которых сняли. Место — общие дела в конце суток звезды
    /// игрока, до подготовки следующих суток; при стазисе их нет.
    pub(crate) fn afterburner_day(&mut self) -> Vec<ShipId> {
        if self.cheat_immortal_tech() || self.cheat_stasis() {
            return Vec::new();
        }
        let mut off = Vec::new();
        for s in self
            .ships
            .values_mut()
            .filter(|s| s.player.is_some() && s.afterburner)
        {
            let threshold = s.ai.pilot_settings.forsage_off;
            // Нижний край ползунка — «никогда».
            let worn = s
                .gear
                .equipment
                .iter()
                .find(|i| i.kind == crate::speed::ENGINE && i.installed)
                .is_some_and(|e| threshold != 0 && e.condition <= f64::from(threshold));
            if worn {
                s.afterburner = false;
                s.ai.speed_recalc = true;
                off.push(s.id);
            }
        }
        // Снятие по износу тоже пересчитывает показатели корабля.
        for &sid in &off {
            self.refresh_without_slots(sid);
        }
        off
    }

    /// `Num 0` / `Num .`: предметы звезды по порядку, которые захват может взять — в зоне захвата или все; хоть
    /// один не в списке подбора — все такие добавляются, иначе все убираются.
    fn pickup_toggle(&mut self, sid: ShipId, all: bool) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let v = View::new(self);
        let range = f64::from(v.hook_range(s).ok_or(Reject::NoSlot)?);
        let st = self.stars.get(&s.star).ok_or(Reject::NoStar)?;
        let fit: Vec<u32> = st
            .items
            .iter()
            .filter(|it| crate::aim::player_hook_takes(&v, s, it))
            .filter(|it| all || (it.x - s.x).hypot(it.y - s.y) <= range)
            .map(|it| it.id)
            .collect();
        if fit.is_empty() {
            return Err(Reject::NoItem);
        }
        let add = fit.iter().any(|id| !s.ai.pickups.contains(id));
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        if add {
            for id in fit {
                if !s.ai.pickups.contains(&id) {
                    s.ai.pickups.push(id);
                }
            }
        } else {
            s.ai.pickups.retain(|id| !fit.contains(id));
        }
        Ok(())
    }

    /// Щелчок по предмету: захват может взять предмет — поставить в список подбора, повторный
    /// щелчок снимает; иначе отказ. Двойной — убрать из списка и вставить в начало.
    fn pickup_one(&mut self, sid: ShipId, item: u32, first: bool) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let v = View::new(self);
        let st = self.stars.get(&s.star).ok_or(Reject::NoStar)?;
        let it = st
            .items
            .iter()
            .find(|i| i.id == item)
            .ok_or(Reject::NoItem)?;
        if s.ai.dropped.contains(&item) || !crate::aim::player_hook_takes(&v, s, it) {
            return Err(Reject::NoItem);
        }
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        if first {
            s.ai.pickups.retain(|&x| x != item);
            s.ai.pickups.insert(0, item);
            return Ok(());
        }
        match s.ai.pickups.iter().position(|&x| x == item) {
            Some(k) => {
                s.ai.pickups.remove(k);
            }
            None => s.ai.pickups.push(item),
        }
        Ok(())
    }

    /// Текст записки цен места: заголовок — место
    /// (`title`, уже с жёлтым именем), дата зелёным, «Система <Star>»; черта из 95 «-»; шапка колонок жёлтым; черта; 8
    /// строк в порядке экрана торговли (товары 0, 1, 5, 4, 3, 2, 6, 7): номер, товар, количество места, «купить / продать»
    /// игроком, «Да» или красное «Нет». Строки — через CR LF, нижней черты нет.
    fn prices_text(
        &self,
        s: &Ship,
        title: &str,
        market: &[MarketSlot; 8],
        legal: &dyn Fn(usize) -> bool,
    ) -> String {
        const Y: &str = "<color=255,240,100>";
        let level = self.trade_skill(s) as usize;
        let yel = |t: &str| format!("{Y}{t}</color>");
        let star = self.stars.get(&s.star).map_or("", |st| st.name.as_str());
        let dash = "-".repeat(95);
        let mut lines = vec![format!(
            "<td=0><align=left>{title}</align><td=230><align=center><color=0,255,0>{}</color></align>\
             <td=400><align=center>{}</align>",
            self.date_text(i64::from(self.day)),
            self.lines("FormGS.StarInfo").replace("<Star>", &yel(star)),
        )];
        lines.push(dash.clone());
        lines.push(format!(
            "<td=10><align=center>{}</align><td=30><align=left>{}</align><td=190><align=center>{}</align>\
             <td=300><align=center>{}</align><td=410><align=center>{}</align>",
            yel(&self.lines("FormGS.ColumnNumber")),
            yel(&self.lines("FormGS.ColumnName")),
            yel(&self.lines("FormGS.ColumnCount")),
            yel(&self.lines("FormGS.ColumnCost")),
            yel(&self.lines("FormGS.ColumnLegality")),
        ));
        lines.push(dash);
        for (i, k) in [0usize, 1, 5, 4, 3, 2, 6, 7].into_iter().enumerate() {
            let slot = &market[k];
            let goods = self.lines(&format!("Items.Goods.Name.{}", k + 1));
            let sell = crate::ai::trade::sale_price_with(&self.rules.balance.factors, slot, level);
            let ok = if legal(k) {
                self.lines("FormGS.LegalityOk")
            } else {
                format!("<color=255,0,0>{}</color>", self.lines("FormGS.LegalityNo"))
            };
            lines.push(format!(
                "<td=10><align=center>{}</align><td=30>{goods}<td=190><align=center>{}</align>\
                 <td=285><align=right>{}</align><td=300><align=center>/</align><td=335><align=right>{sell}</align>\
                 <td=405><align=center>{ok}</align>",
                i + 1,
                slot.count.max(0),
                slot.buy.max(1),
            ));
        }
        lines.join("\r\n")
    }

    /// `Insert` и правый щелчок: в звезде игрока в дальности радара — планеты владельцев 0…4 и 7 и станции,
    /// с которыми можно говорить; на каждую — сообщение вида 7 с ценами, ключ `GOODS` + имя + день (повтор в тот же день
    /// переписывает). Правый щелчок по планете — ещё «в звезде нет своей фракции». Итог — сколько записано.
    fn remember_prices(&mut self, sid: ShipId, obj: Option<u32>) -> Result<usize, Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let out = self.prices_notes(s, obj);
        let day = self.day as i32;
        let n = out.len();
        for (name, text) in out {
            self.upsert_message(sid, &format!("GOODS{name}{day}"), 7, day, text);
        }
        Ok(n)
    }

    /// «Записать цены» места `obj` торговли недоступна: у игрока уже есть сообщение с точно таким же
    /// текстом. После сделки и смены суток числа или дата в тексте другие — кнопка снова доступна.
    pub fn prices_noted(&self, sid: ShipId, obj: u32) -> bool {
        self.ships.get(&sid).is_some_and(|s| {
            let notes = self.prices_notes(s, Some(obj));
            !notes.is_empty()
                && (notes.iter()).all(|(_, t)| s.ai.messages.iter().any(|m| m.text == *t))
        })
    }

    /// Записки цен: имя места и текст; `obj` — планета или станция с битом корабля, `None` — всё в радаре.
    fn prices_notes(&self, s: &Ship, obj: Option<u32>) -> Vec<(String, String)> {
        let r = self.radar_reach(s);
        let near = |x: f64, y: f64| {
            s.planet.is_none() && s.docked.is_none() && !s.hyper && (x - s.x).hypot(y - s.y) <= r
        };
        let mut out: Vec<(String, String)> = Vec::new();
        let faction = self.stars.get(&s.star).is_some_and(|st| st.ai.faction);
        for p in self.planets.values().filter(|p| p.star == s.star) {
            let owner_ok = (0..=4).contains(&p.owner) || p.owner == OWNER_PIRATES;
            let (x, y) = p.pos_at(0.0);
            let pick = match obj {
                None => near(x, y),
                Some(o) => o == p.id && (s.planet == Some(p.id) || (!faction && near(x, y))),
            };
            if owner_ok && pick && p.has_market() {
                let title = self.lines("FormGS.PlanetInfo").replace(
                    "<Planet>",
                    &format!("<color=255,240,100>{}</color>", p.name),
                );
                let legal = |k: usize| crate::planetcmd::legal_for(p, k, s);
                out.push((
                    p.name.clone(),
                    self.prices_text(s, &title, &p.econ.market, &legal),
                ));
            }
        }
        for st in self
            .ships
            .values()
            .filter(|x| x.star == s.star && x.is_station())
        {
            let Some(m) = &st.market else {
                continue;
            };
            let pick = match obj {
                None => near(st.x, st.y),
                Some(o) => {
                    (o == (OBJ_SHIP_BIT | st.id) || o == st.id)
                        && (s.docked == Some(st.id) || near(st.x, st.y))
                }
            };
            if pick && !st.ai.no_talk {
                // У станции — полное имя жёлтым; товар у станции всегда законен.
                let title = format!("<color=255,240,100>{}</color>", self.card_name(st));
                out.push((st.name.clone(), self.prices_text(s, &title, m, &|_| true)));
            }
        }
        out
    }

    fn user_note(&mut self, sid: ShipId, text: &str, goods: u32) -> Result<(), Reject> {
        let text = text.trim_matches(' ');
        if text.trim().is_empty() {
            return Err(Reject::EmptyRecord);
        }
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if (s.ai.messages.iter()).any(|m| m.text.trim() == text.trim()) {
            return Err(Reject::NotNeeded);
        }
        // Заметка — любой показанный текст, но память сервера общая.
        let notes = s.ai.messages.iter().filter(|m| m.kind == 7);
        let (count, bytes) = notes.fold((0, 0), |(n, b), m| (n + 1, b + m.text.len()));
        if text.len() > NOTE_MAX || count >= NOTES || bytes + text.len() > NOTES_BYTES {
            return Err(Reject::NotNeeded);
        }
        let day = self.day as i32;
        let key = if goods == 0 {
            String::new()
        } else {
            format!("GOODS {goods}")
        };
        self.upsert_message(sid, &key, 7, day, text.to_string());
        Ok(())
    }

    /// `F11`: сообщения с `GOODS` в ключе, кроме видов 3 и 9; нет таких — все, кроме видов 3 и 9.
    fn clear_goods_messages(&mut self, sid: ShipId) -> Result<(), Reject> {
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        let keep = |m: &crate::aidata::Message| matches!(m.kind, 3 | 9);
        let goods =
            s.ai.messages
                .iter()
                .any(|m| !keep(m) && m.key.contains("GOODS"));
        let before = s.ai.messages.len();
        if goods {
            s.ai.messages
                .retain(|m| keep(m) || !m.key.contains("GOODS"));
        } else {
            s.ai.messages.retain(keep);
        }
        if s.ai.messages.len() == before {
            return Err(Reject::NotNeeded);
        }
        Ok(())
    }

    /// Нынешний набор надетого: орудия — по местам 0…4, прочее надетое (не корпус) — с
    /// места 5 по порядку трюма, до 11; артефакты — по своим местам.
    /// Предмет в руке `hand` в набор не входит.
    fn config_of(&self, s: &Ship, hand: Option<u32>) -> (Vec<u32>, Vec<u32>) {
        let mut eq = vec![0u32; CONF_EQ];
        let mut art = vec![0u32; CONF_ART];
        let mut next = 5;
        for it in s
            .gear
            .equipment
            .iter()
            .filter(|i| i.installed && i.kind != crate::speed::HULL && Some(i.id) != hand)
        {
            if (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&it.kind) {
                if let Some(p) = self.item_place(s, it).map(usize::from).filter(|p| *p < 5) {
                    eq[p] = it.id;
                }
            } else if next < CONF_EQ {
                eq[next] = it.id;
                next += 1;
            }
        }
        for it in (s.gear.artifacts.iter()).filter(|i| i.installed && Some(i.id) != hand) {
            if let Some(p) = self
                .item_place(s, it)
                .map(usize::from)
                .filter(|p| *p < CONF_ART)
            {
                art[p] = it.id;
            }
        }
        (eq, art)
    }

    /// Запомнить комплектацию `k`.
    pub(crate) fn config_save(&mut self, sid: ShipId, k: usize) -> Result<(), Reject> {
        self.config_save_hand(sid, k, None)
    }

    /// [`World::config_save`] с предметом `hand` в руке: он в набор не попадает.
    fn config_save_hand(&mut self, sid: ShipId, k: usize, hand: Option<u32>) -> Result<(), Reject> {
        if k >= CONFIGS {
            return Err(Reject::NoItem);
        }
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let c = self.config_of(s, hand);
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        s.ai.configs
            .resize(CONFIGS, (vec![0; CONF_EQ], vec![0; CONF_ART]));
        s.ai.configs[k] = c;
        Ok(())
    }

    /// [`World::config_pick`] с предметом `hand` в руке: на время выбора
    /// его нет ни в трюме, ни на складе — в прежний набор он не попадает и из нового не надевается. Остаётся в руке; место,
    /// с которого он снят, могло достаться другому предмету — тогда он уже не надет и вернётся в трюм.
    fn config_pick_hand(
        &mut self,
        sid: ShipId,
        k: usize,
        install: bool,
        hand: Option<u32>,
    ) -> Result<(), Reject> {
        let Some(id) = hand else {
            return self.config_pick(sid, k, install);
        };
        let r = self.with_hand(sid, mv_core::ml::ShipHand::Item(id), |w| {
            w.config_pick(sid, k, install)
        });
        self.yield_place(sid, id);
        r
    }

    /// Выбрать комплектацию `k`: не в гипере, `k` не выбранная; нынешний набор — в прежнюю, выбранная := `k`;
    /// непустая и `install` — снять всё (кроме корпуса) и надеть её предметы из трюма и со склада места (склад — в
    /// трюм без проверки массы); каких нет — место пустое. Сломанное надевается наравне с целым. Записи склада — с
    /// последней к первой, взятое встаёт в конец списка корабля. События: 45 — всему
    /// снаряжению трюма с корпусом и всем артефактам, надетым и нет; 44 — вещам набора в трюме, в артефактах, со склада; затем
    /// 52 — при каждой смене выбранного, и когда набор пуст или `install` нет.
    pub(crate) fn config_pick(
        &mut self,
        sid: ShipId,
        k: usize,
        install: bool,
    ) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        if k >= CONFIGS {
            return Err(Reject::NoItem);
        }
        if s.hyper {
            return Err(Reject::InHyper);
        }
        if usize::from(s.ai.config_sel) == k {
            return Err(Reject::NotNeeded);
        }
        let prev = usize::from(s.ai.config_sel);
        let now = self.config_of(s, None);
        {
            let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
            s.ai.configs
                .resize(CONFIGS, (vec![0; CONF_EQ], vec![0; CONF_ART]));
            if let Some(slot) = s.ai.configs.get_mut(prev) {
                *slot = now;
            }
            s.ai.config_sel = k as u8;
        }
        let picked = |w: &mut World| {
            let none = mv_script::Value::Dword(0);
            let ev = crate::scripts::events::ON_NON_STANDART_EQ_CHANGE;
            w.ship_note(sid, ev, none.clone(), none, 0);
        };
        let (eq, art) = self.ships[&sid].ai.configs[k].clone();
        if !install || (eq.iter().all(|i| *i == 0) && art.iter().all(|i| *i == 0)) {
            picked(self);
            return Ok(());
        }
        self.config_wear(sid, k, true)?;
        picked(self);
        Ok(())
    }

    /// `PlayerEqSet(набор, 2)`: прежний набор не запоминается, запретов нет — и в гипере,
    /// и выбранный надевается заново; события 52, нормализации мест и пересчёта показателей тоже нет. Пустой набор только
    /// становится выбранным.
    pub(crate) fn config_script_pick(&mut self, sid: ShipId, k: usize) -> Result<(), Reject> {
        let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
        s.ai.configs
            .resize(CONFIGS, (vec![0; CONF_EQ], vec![0; CONF_ART]));
        s.ai.config_sel = k as u8;
        let (eq, art) = &s.ai.configs[k];
        if eq.iter().chain(art).all(|i| *i == 0) {
            return Ok(());
        }
        self.config_wear(sid, k, false)
    }

    /// Надеть набор `k`; с `places` — и нормализация мест, без неё снимаются только вещи, для вида
    /// которых у корпуса нет места, — и артефакты, когда мест артефактов нет.
    fn config_wear(&mut self, sid: ShipId, k: usize, places: bool) -> Result<(), Reject> {
        let s = self.ships.get(&sid).ok_or(Reject::NoPlayer)?;
        let (eq, art) = s.ai.configs[k].clone();
        let codes = self.wear_codes();
        // Сначала весь трюм и артефакты получают 45. Номер и исходная позиция
        // нужны потому, что скрипт вправе переместить или удалить следующую вещь.
        let gear = &s.gear;
        let held: Vec<_> = [&gear.equipment, &gear.artifacts]
            .into_iter()
            .enumerate()
            .flat_map(|(a, list)| {
                list.iter()
                    .enumerate()
                    .map(move |(i, it)| (a == 1, i, it.id))
            })
            .collect();
        for &(artifact, i, id) in &held {
            let g = &mut self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?.gear;
            let list = if artifact {
                &mut g.artifacts
            } else {
                &mut g.equipment
            };
            if let Some(it) = crate::wear::item_at(list, i, id)
                && (artifact || (42..=68).contains(&it.kind))
            {
                // Собственный корпус остаётся первым, флаг у него тоже снимается.
                it.installed = false;
                if !artifact {
                    it.target = (0, 0);
                }
                if codes {
                    let event = it.clone();
                    self.equip_event(&event, false);
                }
            }
        }

        // Событие 44 сразу за установкой, до нормализации мест.
        let equip = |w: &mut World, artifact: bool, i: usize, id: u32| -> Result<(), Reject> {
            let set = if artifact { &art } else { &eq };
            let Some(p) = set.iter().position(|&n| n == id && id != 0) else {
                return Ok(());
            };
            let g = &mut w.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?.gear;
            let list = if artifact {
                &mut g.artifacts
            } else {
                &mut g.equipment
            };
            if let Some(it) = crate::wear::item_at(list, i, id)
                && it.kind != crate::speed::HULL
            {
                it.installed = true;
                if artifact || p < 5 {
                    it.cell = (it.cell & 0x80) | p as u8;
                }
                if codes {
                    let event = it.clone();
                    w.equip_event(&event, true);
                }
            }
            Ok(())
        };
        for (artifact, i, id) in held {
            equip(self, artifact, i, id)?;
        }
        let want: Vec<u32> = eq
            .iter()
            .chain(&art)
            .copied()
            .filter(|&id| id != 0)
            .collect();
        let mut stored = false;
        for id in self.storage_for_set(sid, &want) {
            let Some(it) = self.storage_take(sid, id) else {
                continue;
            };
            let artifact = crate::shipcmd::ARTIFACTS.contains(&it.kind);
            let g = &mut self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?.gear;
            let list = if artifact {
                &mut g.artifacts
            } else {
                &mut g.equipment
            };
            let i = list.len();
            list.push(it);
            stored = true;
            equip(self, artifact, i, id)?;
        }
        if places {
            self.normalize_places(sid);
        } else {
            let c = self.slot_counts(self.ships.get(&sid).ok_or(Reject::NoPlayer)?);
            let s = self.ships.get_mut(&sid).ok_or(Reject::NoPlayer)?;
            for it in s.gear.equipment.iter_mut().filter(|i| i.installed) {
                let gear = it.kind.checked_sub(43).map(usize::from);
                if gear.and_then(|v| c.gear.get(v)) == Some(&0) {
                    it.installed = false;
                }
            }
            if c.artifacts == 0 {
                s.gear
                    .artifacts
                    .iter_mut()
                    .for_each(|a| a.installed = false);
            }
        }
        if stored {
            self.refresh_storage_pages(sid);
        }
        Ok(())
    }
}
