//! Итоги серий боссов: дни завершения серий — поле «ходы боссов» `[8]` Террон, `[9]` Келлер, `[10]` Блазер. Пишет их только этот суточный шаг, без тяг: по сериям Террон,
//! Келлер, Блазер; серия, чей день ещё 0, закрывается днём `N` (номер суток), если её босса нет в мире или стоит
//! причина: Террон — «к звезде» `[3]`; Келлер — уход `[4]` или звезда исследования `[5]`; Блазер — посадка `[6]`.
//!
//! Закрытие серии: прогресс её исследования := 100; при неразбитой коалиции — сообщение вида 3 `TerronWin` /
//! `KellerWin` / `BlazerWin` каждому игроку (`FormRuinsRC.Win.AddNews`, `<Date>` — дата дня итога); посадка Блазера
//! снимает вражду с ним в его звезде. Исход серии — [`World::boss_outcome`]. Достижения серии (Б5 п. 4) — каждому
//! игроку партии, событие мира.
//!
//! Следом — поражение коалиции: [`World::coalition_defeat_day`].
//!
//! Сообщение получают все игроки партии.

use crate::model::*;

/// Ходы боссов: день «к звезде» Террона, день ухода Келлера, звезда исследования, планета посадки Блазера, дни
/// завершения серий Террона, Келлера, Блазера, день поражения коалиции.
const TERRON_TO_STAR: usize = 3;
const KELLER_LEAVE: usize = 4;
const KELLER_RESEARCH: usize = 5;
const BLAZER_LANDING: usize = 6;
const DONE: [usize; 3] = [10, 9, 8];
/// День и вид победы пиратов, день поражения коалиции.
const PIRATE_WIN_DAY: usize = 11;
const PIRATE_WIN_KIND: usize = 12;
const COALITION_BEATEN: usize = 13;

/// Ключи сообщений итогов по серии (0 Блазер, 1 Келлер, 2 Террон).
pub(crate) const WIN_KEYS: [&str; 3] = ["BlazerWin", "KellerWin", "TerronWin"];

impl World {
    /// Б5: итоги серий боссов (см. шапку модуля). Номер суток `N` ещё не увеличен.
    pub(crate) fn boss_series_day(&mut self) {
        if self.ai.boss_turns.len() < 14 {
            self.ai.boss_turns.resize(14, 0);
        }
        let n = i64::from(self.day);
        // Порядок шага: Террон, Келлер, Блазер.
        for series in [2usize, 1, 0] {
            if self.ai.boss_turns[DONE[series]] != 0 {
                continue;
            }
            let id = self.ai.bosses[series];
            let gone = id == 0 || !self.ships.contains_key(&id);
            let t = |i: usize| self.ai.boss_turns[i] != 0;
            let cause = match series {
                2 => t(TERRON_TO_STAR),
                1 => t(KELLER_LEAVE) || t(KELLER_RESEARCH),
                _ => t(BLAZER_LANDING),
            };
            if !gone && !cause {
                continue;
            }
            self.ai.boss_turns[DONE[series]] = n;
            self.script_log
                .push(format!("итог серии босса {}: сутки {n}", WIN_KEYS[series]));
            self.ai.research[series].0 = 100.0;
            if self.ai.boss_turns[COALITION_BEATEN] == 0 {
                self.boss_series_message(series, n);
            }
            if series == 0 && !gone {
                self.blazer_peace(id);
            }
            let key = match series {
                2 if gone => (self.ai.boss_turns[2] != 0).then_some("TERRONBATTLE"),
                2 => Some("TERRONSTAR"),
                1 if gone => Some("KELLERDESTROY"),
                1 => (self.ai.boss_turns[KELLER_LEAVE] != 0).then_some("KELLERRESEARCH"),
                _ if gone && self.ai.boss_turns[7] == 0 => Some("TERMINATOR"),
                _ if gone => Some("BLAZERPROGRAM"),
                _ => Some("BLAZERPIECE"),
            };
            if let Some(key) = key {
                self.ach_world(key);
            }
        }
    }

    /// Поражение коалиции, раз в сутки
    /// галактики, если всё сразу:
    /// - есть игрок — пират клана (владелец 7) не в звезде главной пиратской планеты (в кооперативе — хоть один такой
    ///   игрок; решение движка), вид победы пиратов не 3, коалиция ещё не разбита;
    /// - коалиционных звёзд (без своей фракции) 0;
    /// - ни одна звезда не отменяет поражения ([`World::coalition_holds`]).
    ///
    /// Тогда: сообщения итогов серий `BlazerWin` / `TerronWin` / `KellerWin` вида 3 — вид 4, «не прочитано»; выдающихся
    /// рейнджеров нет; день разгрома, день и вид победы пиратов := `N`, `N`, 5; `PIRATEWIN` каждому игроку; пузырь
    /// (звук вида 1, всегда) и новость 35 `GalaxyNews.Globals.CoalitionDefeated` с вариантом по `N div 23`.
    pub(crate) fn coalition_defeat_day(&mut self) {
        use crate::ai::view::OWNER_PIRATES;
        if self.ai.boss_turns.len() < 14 {
            self.ai.boss_turns.resize(14, 0);
        }
        if self.ai.boss_turns[PIRATE_WIN_KIND] == 3 || self.ai.boss_turns[COALITION_BEATEN] != 0 {
            return;
        }
        let main_star = self
            .planets
            .values()
            .find(|p| p.ai.main_pirate)
            .map(|p| p.star);
        let pirate_player = self
            .players
            .values()
            .filter_map(|p| self.ships.get(&p.ship))
            .any(|s| s.owner == OWNER_PIRATES && Some(s.star) != main_star);
        if !pirate_player {
            return;
        }
        let v = crate::ai::view::View::new(self);
        if v.coalition_stars > 0 || self.stars.keys().any(|&z| self.coalition_holds(&v, z)) {
            return;
        }
        drop(v);
        let n = i64::from(self.day);
        let ships: Vec<ShipId> = self
            .ships
            .values()
            .filter(|s| s.human || s.player.is_some())
            .map(|s| s.id)
            .collect();
        for &sid in &ships {
            if let Some(s) = self.ships.get_mut(&sid) {
                for m in s.ai.messages.iter_mut() {
                    if m.kind == 3 && WIN_KEYS.contains(&m.key.as_str()) {
                        m.set_kind_silent(4);
                    }
                }
            }
        }
        self.ai.outstanding = [0; 3];
        self.ai.boss_turns[COALITION_BEATEN] = n;
        self.ai.boss_turns[PIRATE_WIN_DAY] = n;
        self.ai.boss_turns[PIRATE_WIN_KIND] = 5;
        self.script_log
            .push(format!("поражение коалиции: сутки {n}"));
        self.ach_world("PIRATEWIN");
        let text = self.news_text("GalaxyNews.Globals.CoalitionDefeated", (n / 23) as i32, &[]);
        let day = self.day as i32;
        for sid in ships {
            if let Some(i) = self.upsert_message(sid, "", 0, day, text.clone()) {
                self.message_targets(sid, i, [0; 3], [0; 3], 1);
            }
        }
        self.ai.add_news(35, self.day, text);
    }

    /// Звезда `star` не даёт поражению коалиции случиться. Корабли её списка —
    /// подряд, летящие к ней в гипере и стоящие — тоже:
    /// - любой в положении «военный коалиции» — да;
    /// - рейнджер, военный, пират или транспорт рас 0…4: звезда под доминаторами или своей фракции — да; сам он «активный
    ///   коалиции» — звезда спорная, и дальше список не смотрится;
    /// - у спорной звезды сила положений 2 и 3 (станции тоже) ×3 больше силы положений 7 и 8 — да.
    fn coalition_holds(&self, v: &crate::ai::view::View, star: StarId) -> bool {
        use crate::ai::relation::{
            ST_ACTIVE_COALITION, ST_ACTIVE_PIRATE, ST_MIL_COALITION, ST_MIL_PIRATE,
        };
        use crate::ai::view::{
            LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, SIDE_DOMINATORS,
        };
        let Some(st) = self.stars.get(&star) else {
            return false;
        };
        let mut disputed = false;
        for s in self.ships.listed(star) {
            if s.ai.standing == ST_MIL_COALITION {
                return true;
            }
            let ordinary = self.is_player_ship(s)
                || matches!(
                    s.look.label,
                    LABEL_RANGER | LABEL_MILITARY | LABEL_PIRATE | LABEL_TRANSPORT
                );
            if !ordinary || !(0..=4).contains(&s.owner) {
                continue;
            }
            if st.ai.control[0] == SIDE_DOMINATORS || st.ai.faction {
                return true;
            }
            if s.ai.standing == ST_ACTIVE_COALITION {
                disputed = true;
                break;
            }
        }
        let force = |of: [u8; 2]| -> f64 {
            (self.ships.in_star(star))
                .filter(|s| of.contains(&s.ai.standing))
                .map(|s| crate::ai::power::strength(v, s))
                .sum()
        };
        disputed
            && force([ST_MIL_COALITION, ST_ACTIVE_COALITION]) * self.rules.balance.series.coalition
                > force([ST_ACTIVE_PIRATE, ST_MIL_PIRATE])
    }

    /// Сообщение вида 3 об итоге серии каждому игроку: запись с тем же ключом обновляется.
    fn boss_series_message(&mut self, series: usize, day: i64) {
        let text = self
            .lines("FormRuinsRC.Win.AddNews")
            .replace("<Date>", &crate::talk::yellow(&self.date_text(day)));
        let ships: Vec<ShipId> = self.players.values().map(|p| p.ship).collect();
        for sid in ships {
            self.upsert_message(sid, WIN_KEYS[series], 3, day as i32, text.clone());
        }
    }

    /// Серию Блазера закрыла посадка, Блазер жив и в обычном космосе: его «враг» — нет; у кораблей его звезды «враг» и
    /// «перемирие» с Блазером — нет. Приказы и ракеты не меняются.
    fn blazer_peace(&mut self, blazer: ShipId) {
        let Some(b) = self.ships.get_mut(&blazer) else {
            return;
        };
        if b.hyper || b.planet.is_some() {
            return;
        }
        b.ai.enemy = 0;
        let star = b.star;
        for s in self.ships.values_mut().filter(|s| s.star == star) {
            if s.ai.enemy == blazer {
                s.ai.enemy = 0;
            }
            if s.ai.truce == blazer {
                s.ai.truce = 0;
            }
        }
    }
}

impl World {
    /// Облик звезды после превращения восстанавливается по биту 30 и при чтении старой партии. Кадр превращения и настройка AnimStar у каждого клиента свои.
    pub fn restore_terron_star(&mut self) {
        let id = self.ai.bosses[2];
        if self.boss_turn(TERRON_TO_STAR) & (1 << 30) != 0
            && id != 0
            && let Some(t) = self.ships.get(&id)
            && let Some(star) = self.stars.get_mut(&t.star)
        {
            star.graph = "Star.TerronAfter".into();
        }
    }

    pub(crate) fn terron_arrival(&mut self, star: StarId) {
        if self.terron_phase() != 1 {
            return;
        }
        let id = self.ai.bosses[2];
        let Some(t) = self.ships.get(&id).filter(|_| id != 0) else {
            return;
        };
        if t.star != star || t.hyper || t.planet.is_some() || t.docked.is_some() {
            return;
        }
        let (dx, dy) = (
            t.x + self.rules.balance.series.offset,
            t.y + self.rules.balance.series.offset,
        );
        if dx * dx + dy * dy >= self.rules.balance.success.near2 {
            return;
        }
        if self.ai.boss_turns.len() < 14 {
            self.ai.boss_turns.resize(14, 0);
        }
        self.ai.boss_turns[TERRON_TO_STAR] = i64::from(self.day) | (1 << 30);
        self.restore_terron_star();
        // В звезде игрока экран системы убирает Террона уже после дел планет.
        // Пока что его видят гарнизоны.
        if !self.player_stars().contains(&star) {
            self.terron_jump(id, star);
        }
    }

    /// Перед показом карты всем участникам или после импорта до следующего хода.
    pub(crate) fn finish_terron_transition(&mut self) {
        // В стазисе мир стоит.
        if self.cheat_stasis() {
            return;
        }
        let turn = self.boss_turn(TERRON_TO_STAR);
        if turn & (3 << 29) != (1 << 30) || turn & 0x0fff_ffff > i64::from(self.day) {
            return;
        }
        let id = self.ai.bosses[2];
        if let Some(t) = self.ships.get(&id)
            && id != 0
            && !t.hyper
            && t.planet.is_none()
            && t.docked.is_none()
            && self.player_stars().contains(&t.star)
        {
            self.terron_jump(id, t.star);
        }
    }

    fn terron_jump(&mut self, id: ShipId, star: StarId) {
        let pos = self.next_list_pos;
        self.next_list_pos += 1;
        let s = self.ships.get_mut(&id).expect("проверено");
        s.hyper = true;
        // Точка (0, 0) относится к кораблю, а не к приказу. При прыжке
        // на месте предыдущая звезда и точка назначения приказа остаются прежними.
        (s.x, s.y) = (0.0, 0.0);
        s.list_pos = pos;
        s.order.kind = OrderKind::Jump;
        s.order.obj = star;
        s.order.state = 2;
    }
}

impl World {
    /// «Дисквалифицирован» записи «Рекордов»: хоть одно — признак защиты 1 или
    /// 2, «тонкая настройка», свои правила включены (первый байт правил), код ошибки целостности ≠ 0, очки читов ≠ 0.
    pub fn disqualified(&self) -> bool {
        let p = &self.ai.protection;
        p.flags[0]
            || p.flags[1]
            || p.fine_tune
            || self.ai.rules.first().is_some_and(|b| *b != 0)
            || p.values[2] != 0
            || p.cheat_points != 0
    }
}
