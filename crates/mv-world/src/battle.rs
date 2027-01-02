use crate::ai::view::{
    LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, SIDE_COALITION,
    SIDE_DOMINATORS, SIDE_PIRATES,
};
use crate::model::*;

/// Созвездие, где боя нет.
const FORBIDDEN_CONSTELLATION: u32 = 20;
/// Положение станций видов 6…13.
const STATION_STANDING: [u8; 8] = [2, 6, 2, 3, 3, 5, 8, 1];
/// Владелец «пираты».
const PIRATES: i32 = 7;

/// Кто присутствует в звезде.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Presence {
    pub dominators: bool,
    pub coalition: bool,
    pub pirates: bool,
    pub faction: bool,
    to_coalition: bool,
    neutral: bool,
    to_pirates: bool,
    player_near: bool,
    player_pirate: bool,
}

/// Значок боя на карте галактики по сторонам: коалиция `k`, пираты `p`, доминаторы или
/// своя фракция `d`, игрок или его напарник рядом `near`. 0 — не рисуется (игрок рядом, а двух сторон нет);
/// 1 `BattleRoyale`, 2 `BattleNormalsVsPirates`, 3 `BattleNormalsVsDominators`, 4 `BattlePiratesVsDominators`,
/// 5 `Defend`.
pub fn map_battle_icon(k: bool, p: bool, d: bool, near: bool) -> u8 {
    let two = (k || p) && (p || d) && (k || d);
    if near && !two {
        return 0;
    }
    match (k, p, d) {
        (true, true, true) => 1,
        (true, true, false) => 2,
        (true, false, true) => 3,
        (false, true, true) => 4,
        _ => 5,
    }
}

impl Presence {
    fn mark(&mut self, standing: u8) {
        match standing {
            0 => self.dominators = true,
            2 | 3 => self.coalition = true,
            4 => self.to_coalition = true,
            5 => self.neutral = true,
            6 => self.to_pirates = true,
            7 | 8 => self.pirates = true,
            9 => self.faction = true,
            _ => {}
        }
    }
}

impl World {
    /// Конец суток звезды: положение кораблей, затем бой и владение (без игрока в галактике — нет),
    /// затем серия доминаторов звезды.
    pub fn star_battle(&mut self, star: StarId) {
        self.star_standings(star);
        if self.ships.values().any(|s| self.is_player_ship(s)) {
            self.star_side(star, &[]);
        }
        self.star_series(star);
        self.recount_quest_star(star);
        self.recount_star_types(star);
    }

    /// Пересчёт боя звезды при гибели корабля: `gone` — погибшие в эти сутки раньше него (в присутствии
    /// сторон их нет); без игрока в галактике — ничего.
    pub(crate) fn death_recount(&mut self, star: StarId, gone: &[ShipId]) {
        if self.ships.values().any(|s| self.is_player_ship(s)) {
            self.star_side(star, gone);
        }
    }

    /// Тот же пересчёт при переносе гибели в мир, с записью смены стороны в журнал партии.
    pub(crate) fn death_recount_after(&mut self, star: StarId, gone: &[ShipId], dead: ShipId) {
        let before = self.stars.get(&star).map(|st| st.ai.control[0]);
        self.death_recount(star, gone);
        if let (Some(before), Some(st)) = (before, self.stars.get(&star)) {
            let after = st.ai.control[0];
            if before != after {
                self.script_log.push(format!(
                    "сторона звезды {star}: {before} → {after} (гибель {dead})"
                ));
            }
        }
    }

    /// Серия доминаторов звезды: доминаторы звезды в обычном пространстве по
    /// сериям — без боссов и своей фракции (положение 9); босс в звезде даёт +1 своей серии (Блазер 0, Келлер 1,
    /// Террон 2). Ровно одна серия больше 0 — серия звезды := она, иначе прежняя. Сторона звезды не важна.
    /// Доминаторы под действующей программой игрока (`dom_program`) не в счёт.
    fn star_series(&mut self, star: StarId) {
        let mut n = [0u32; 3];
        for s in self
            .ships
            .in_star(star)
            .filter(|s| !s.hyper && s.planet.is_none() && s.docked.is_none())
        {
            if let Some(i) = self.ai.bosses.iter().position(|b| *b == s.id) {
                n[i.min(2)] += 1;
                continue;
            }
            if s.ai.standing == 9 || crate::dom_program::program_on(s).is_some() {
                continue;
            }
            if let Some(c) = crate::combat::dom_series(s).and_then(|x| n.get_mut(usize::from(x))) {
                *c += 1;
            }
        }
        let mut live = (0..3u8).filter(|&i| n[usize::from(i)] > 0);
        if let (Some(one), None) = (live.next(), live.next())
            && let Some(st) = self.stars.get_mut(&star)
        {
            st.ai.control[2] = one;
        }
    }

    /// Положение всех кораблей списка звезды — с конца списка к началу.
    pub fn star_standings(&mut self, star: StarId) {
        let mut ids: Vec<(u32, ShipId)> = self
            .ships
            .in_star(star)
            .map(|s| (s.list_pos, s.id))
            .collect();
        ids.sort_unstable();
        for &(_, id) in ids.iter().rev() {
            let Some(v) = self.ships.get(&id).and_then(|s| self.standing_of(s)) else {
                continue;
            };
            if let Some(s) = self.ships.get_mut(&id) {
                s.ai.standing = v;
            }
        }
    }

    /// Непустой текст состояния привязки корабля `id` к скрипту; нет — `None`.
    pub(crate) fn script_state_text(&self, id: ShipId) -> Option<&str> {
        self.ai.scripts.scripts.iter().find_map(|r| {
            r.ships
                .iter()
                .find(|x| x.ship == id && !x.text.is_empty())
                .map(|x| x.text.as_str())
        })
    }

    /// Владелец, по которому считается положение пирата и рейнджера: владелец игрока, если игрок — его напарник.
    fn standing_owner(&self, s: &Ship) -> i32 {
        self.ships
            .get(&s.ai.partner)
            .filter(|p| s.ai.partner != 0 && self.is_player_ship(p))
            .map_or(s.owner, |p| p.owner)
    }

    pub(crate) fn standing_of(&self, s: &Ship) -> Option<u8> {
        let control = self
            .stars
            .get(&s.star)
            .map_or(SIDE_COALITION, |st| st.ai.control[0]);
        let wins = s.ai.system_wins;
        if self.is_player_ship(s) || s.look.label == 255 {
            return Some(self.player_standing(s, control));
        }
        match self.script_state_text(s.id) {
            Some(t) if !t.starts_with("SubFaction") => return Some(9),
            Some(t) if t.contains("FixedStanding") => return None,
            _ => {}
        }
        Some(match s.look.label {
            // Блазер, когда задана планета посадки Блазера, — нейтральный.
            LABEL_DOMINATOR if s.id == self.ai.bosses[0] && self.boss_turn(6) != 0 => 5,
            LABEL_DOMINATOR => 0,
            LABEL_PIRATE => {
                let w = self.standing_owner(s);
                if s.ai.prison > 0 || (s.look.pirate_kind == 0 && w != PIRATES) {
                    5
                } else if s.look.pirate_kind != 0 {
                    // Особый пират — военный пират (8) только у пиратов; с другим владельцем — пассивный (6).
                    if w == PIRATES { 8 } else { 6 }
                } else if wins[2] > 0 || control == SIDE_PIRATES {
                    7
                } else {
                    6
                }
            }
            LABEL_RANGER => {
                if s.ai.prison > 0 {
                    5
                } else {
                    ranger_side(self.standing_owner(s), wins, control, self.pirates_won_3())
                }
            }
            LABEL_TRANSPORT => {
                if wins[1] > 0 && !self.coalition_beaten() {
                    3
                } else {
                    4
                }
            }
            LABEL_MILITARY => 2,
            5 => self.drone_standing(s, control),
            k @ 6..=12 => STATION_STANDING[usize::from(k - 6)],
            13 => return None,
            _ => 1,
        })
    }

    /// Положение транклюкатора: без хозяина — 1; иначе по положению хозяина, посчитанному заново
    /// (закреплённое скриптом — как есть): хозяин в этой же звезде или его положение 2 или 8 — как у хозяина; 3 или 4 —
    /// 3 в звезде коалиции или доминаторов, иначе 5; 6 или 7 — 7 в звезде доминаторов или пиратов, иначе 5; прочее — как
    /// у хозяина.
    fn drone_standing(&self, s: &Ship, control: u8) -> u8 {
        let Some(m) =
            s.ai.drone
                .as_ref()
                .and_then(|d| self.ships.get(&d.master))
                .filter(|m| m.id != s.id && m.look.label != 5)
        else {
            return 1;
        };
        let ms = self.standing_of(m).unwrap_or(m.ai.standing);
        if m.star == s.star || matches!(ms, 2 | 8) {
            return ms;
        }
        match ms {
            3 | 4 if matches!(control, SIDE_COALITION | SIDE_DOMINATORS) => 3,
            6 | 7 if matches!(control, SIDE_DOMINATORS | SIDE_PIRATES) => 7,
            3 | 4 | 6 | 7 => 5,
            x => x,
        }
    }

    /// Положение игрока: в тюрьме — 5; иначе как рейнджер, затем 3 → 2, если главная
    /// пиратская планета в этой звезде.
    fn player_standing(&self, s: &Ship, control: u8) -> u8 {
        if s.ai.jailed() {
            return 5;
        }
        let v = ranger_side(s.owner, s.ai.system_wins, control, false);
        let main = self
            .planets
            .values()
            .any(|p| p.star == s.star && p.ai.main_pirate);
        if v == 3 && main { 2 } else { v }
    }
}

/// Сторона рейнджера по владельцу `w`: не пират — 3 при победах над пиратами в системе или звезде коалиции, иначе 4; пират — 7 при победах
/// над «обычными» или звезде пиратов, иначе 6.
fn ranger_side(w: i32, wins: [u16; 4], control: u8, pirates_won_3: bool) -> u8 {
    if w != PIRATES || pirates_won_3 {
        if wins[1] > 0 || control == SIDE_COALITION {
            3
        } else {
            4
        }
    } else if wins[2] > 0 || control == SIDE_PIRATES {
        7
    } else {
        6
    }
}

impl World {
    /// Корабль учитывается в присутствии: не в гипере, не на необитаемой планете, не пристыкован (игроку
    /// стыковка не мешает); игрок на планете или в доке — только при стоянке не больше 2 суток или с открытым экраном
    /// текстового квеста.
    pub(crate) fn counted(&self, s: &Ship) -> bool {
        if s.hyper {
            return false;
        }
        let player = self.is_player_ship(s);
        let empty = s
            .planet
            .and_then(|p| self.planets.get(&p))
            .is_some_and(|p| p.owner == crate::econ::OWNER_EMPTY);
        if empty || (s.docked.is_some() && !player) {
            return false;
        }
        !(player
            && !self.quest_screen_open(s)
            && (s.planet.is_some() || s.docked.is_some())
            && s.ai.days_docked > self.rules.balance.star_war.dock)
    }

    /// Присутствие сторон в звезде.
    pub fn presence(&self, star: StarId) -> Presence {
        self.presence_without(star, &[])
    }

    /// Присутствие сторон без кораблей `gone`.
    fn presence_without(&self, star: StarId, gone: &[ShipId]) -> Presence {
        let mut p = Presence::default();
        let Some(st) = self.stars.get(&star) else {
            return p;
        };
        let mut direct = false;
        for s in self
            .ships
            .in_star(star)
            .filter(|s| self.counted(s) && !gone.contains(&s.id))
        {
            p.mark(s.ai.standing);
            if self.is_player_ship(s) {
                direct = true;
                p.player_near = true;
                p.player_pirate = s.owner == PIRATES;
            } else if !direct
                && let Some(leader) = self
                    .ships
                    .get(&s.ai.partner)
                    .filter(|x| self.is_player_ship(x))
            {
                p.player_near = true;
                p.player_pirate = leader.owner == PIRATES;
            }
        }
        let control = st.ai.control[0];
        if control == SIDE_COALITION && !p.coalition {
            self.planet_defenders(star, gone, &mut p);
        }
        side_rules(&mut p, control, st.ai.faction);
        self.war_results(&mut p, control, st.ai.faction, st.ai.control[2]);
        if control == SIDE_DOMINATORS && p.coalition && p.pirates && !p.dominators {
            self.dispute(star, gone, &mut p);
        }
        p
    }

    pub fn map_battle(&self, star: StarId) -> u8 {
        if !self.stars.get(&star).is_some_and(|s| s.ai.battle) {
            return 0;
        }
        let p = self.presence(star);
        map_battle_icon(
            p.coalition,
            p.pirates,
            p.dominators || p.faction,
            p.player_near,
        )
    }

    /// Из звезды ведёт дыра: звезда 1 какой-нибудь дыры, карта боя не `NoEntry`.
    pub fn map_hole(&self, star: StarId) -> bool {
        self.holes
            .values()
            .any(|h| h.star1 == star && h.map != "NoEntry")
    }

    /// Число поля 54 корня; нет — 0.
    pub(crate) fn boss_turn(&self, i: usize) -> i64 {
        self.ai.boss_turns.get(i).copied().unwrap_or(0)
    }

    /// Правило партии «уровень доминаторов»:
    /// 1…3 с 666-х суток включительно, иначе 0.
    pub(crate) fn dom_level(&self) -> u8 {
        if self.day >= self.rules.balance.star_war.cheat {
            self.ai.cheat_modes[0].min(3)
        } else {
            0
        }
    }

    pub fn mods_line(&self) -> Vec<String> {
        let p = &self.ai.protection;
        let m = &self.ai.cheat_modes;
        let warning = || "Cheat.Warning".to_string();
        let mut out = Vec::new();
        if m.iter().all(|&x| x == 0) && !p.fine_tune {
            if p.cheat_points != 0 {
                out.push(warning());
            }
            return out;
        }
        let name: String = p.dump_name.chars().step_by(2).collect();
        let named = !name.is_empty();
        if named {
            out.push(name);
        }
        if if named {
            p.cheat_points != 0
        } else {
            p.fine_tune
        } {
            out.push(warning());
        }
        let level = ["", "DomikHorrible", "DomikNightmare", "DomikHellish"];
        if let Some(k) = level.get(usize::from(m[0])).filter(|k| !k.is_empty()) {
            out.push(format!("Cheat.Mod_{k}"));
        }
        for (k, on) in ["Technic", "Ammo", "God", "Ultrascan", "Stasis"]
            .iter()
            .zip(&m[1..])
        {
            if *on == 1 {
                out.push(format!("Cheat.Mod_{k}"));
            }
        }
        out
    }

    /// Чит «бессмертная техника» (поле 56, байт 1): снаряжение игрока не изнашивается.
    pub(crate) fn cheat_immortal_tech(&self) -> bool {
        self.ai.cheat_modes[1] != 0
    }

    /// Режим «патроны» (поле 56, байт 2) у корабля игрока: боезапас орудий не тратится, топливо при уходе в гипер не
    /// списывается.
    pub(crate) fn cheat_ammo(&self, id: ShipId) -> bool {
        self.ai.cheat_modes[2] == 1 && self.ships.get(&id).is_some_and(|s| self.is_player_ship(s))
    }

    /// Чит «стазис»: мир стоит, действуют только игроки — [`World::next_day_observed`],
    /// [`crate::combat::Fight::stands_still`].
    pub fn cheat_stasis(&self) -> bool {
        self.ai.cheat_modes[5] != 0
    }

    /// Фаза «Террон идёт к звезде»: день `[3]` поля 54 — 0 нет; `0 < [3] < 2³⁰`
    /// — 1 (идёт); `[3] ≥ 2³⁰` — 2 (дошёл).
    pub(crate) fn terron_phase(&self) -> u8 {
        match self.boss_turn(3) {
            t if t >= 1 << 30 => 2,
            t if t > 0 => 1,
            _ => 0,
        }
    }

    /// Коалиция разбита (день поражения коалиции ≠ 0).
    pub(crate) fn coalition_beaten(&self) -> bool {
        self.boss_turn(13) != 0
    }

    /// Победа пиратов вида 3.
    pub(crate) fn pirates_won_3(&self) -> bool {
        self.boss_turn(11) != 0 && self.boss_turn(12) == 3
    }

    /// Итоги войны: коалиция разбита — её корабли вне её звёзд считаются пиратами; победа пиратов вида 3
    /// — пираты вне своих звёзд считаются коалицией; пустая звезда доминаторов без своей фракции с завершённой серией
    /// (Блазер — серия 0, Террон — 2) — коалиции, а если коалиция разбита — пиратов.
    fn war_results(&self, p: &mut Presence, control: u8, faction: bool, series: u8) {
        let beaten = self.coalition_beaten();
        if beaten && control != SIDE_COALITION {
            p.pirates |= p.coalition;
            p.coalition = false;
        }
        if self.pirates_won_3() && control != SIDE_PIRATES {
            p.coalition |= p.pirates;
            p.pirates = false;
        }
        let done = match series {
            0 => self.boss_turn(10) != 0,
            2 => self.boss_turn(8) != 0,
            _ => false,
        };
        let empty = !(p.dominators || p.coalition || p.pirates || p.faction);
        if control == SIDE_DOMINATORS && !faction && empty && done {
            if beaten {
                p.pirates = true;
            } else {
                p.coalition = true;
            }
        }
    }

    /// Свои военные обитаемых планет коалиции звезды, по записанному положению: гарнизоны и те, кто числится
    /// в самой звезде не в гипере, где бы ни стоял, — у станции и на необитаемой планете тоже.
    fn planet_defenders(&self, star: StarId, gone: &[ShipId], p: &mut Presence) {
        let ours = |s: &Ship| {
            s.look.label == LABEL_MILITARY
                && !self.is_player_ship(s)
                && !s.hyper
                && !gone.contains(&s.id)
                // Выпавший из списка планеты, уходившей к пиратам, ей больше не свой.
                && self.disowned.get(&s.id) != Some(&s.ai.home)
                && (self.planets.get(&s.ai.home))
                    .is_some_and(|x| x.star == star && (0..=4).contains(&x.owner))
        };
        for s in self.ships.in_star(star).filter(|s| ours(s)) {
            p.mark(s.ai.standing);
        }
        for (pid, list) in &self.garrison {
            let ok = self
                .planets
                .get(pid)
                .is_some_and(|x| x.star == star && (0..=4).contains(&x.owner));
            if ok {
                for g in list.iter().filter(|g| !g.hyper) {
                    p.mark(g.ai.standing);
                }
            }
        }
    }

    /// Спор коалиции и пиратов в звезде доминаторов без доминаторов. Отбор свой, шире [`World::counted`]: NPC — все не в гипере, и у станции, и на необитаемой планете; игрок на планете или у станции —
    /// при стоянке не больше 2 суток, открытый экран квеста не помогает, необитаемая планета не мешает.
    fn dispute(&self, star: StarId, gone: &[ShipId], p: &mut Presence) {
        let argues = |s: &Ship| {
            !s.hyper
                && !gone.contains(&s.id)
                && (!self.is_player_ship(s)
                    || (s.planet.is_none() && s.docked.is_none())
                    || s.ai.days_docked <= self.rules.balance.star_war.dock)
        };
        let (mut k, mut pp, mut k4, mut p6) = (0u32, 0u32, 0u32, 0u32);
        // Своя фракция (9) в споре не участвует: признаки — только у 2, 3, 7 и 8.
        let mut has = [false; 10];
        for s in self.ships.in_star(star).filter(|s| argues(s)) {
            if !matches!(s.look.label, 1..=4) && !self.is_player_ship(s) {
                continue;
            }
            let wins = u32::from(s.ai.system_wins[0]);
            let st = s.ai.standing;
            has[usize::from(st.min(9))] = true;
            match st {
                2 | 3 => k += wins,
                4 => (k, k4) = (k + wins, k4 + wins),
                6 => (pp, p6) = (pp + wins, p6 + wins),
                7 | 8 => pp += wins,
                _ => {}
            }
        }
        let both = (has[8] && (has[2] || has[3])) || (has[2] && has[7]);
        // Кто уходит из присутствия: `true` — коалиция, `false` — пираты; обе стороны «боевые» — обе остаются.
        let drop_coalition = match () {
            _ if k < p6 => true,
            _ if pp < k4 => false,
            _ if both => return,
            _ if k != pp => k < pp,
            _ => p.player_near && p.player_pirate,
        };
        if drop_coalition {
            p.coalition = false;
        } else {
            p.pirates = false;
        }
    }

    /// Новость боя `kind` можно дать: созвездие звезды видно, коалиция не разбита, таких
    /// новостей в списке галактики меньше двух.
    fn battle_news_ok(&self, star: StarId, kind: u8) -> bool {
        let visible = self
            .ai
            .constellations
            .iter()
            .any(|c| c.visible && c.stars.contains(&star));
        visible
            && !self.coalition_beaten()
            && self.ai.news.iter().filter(|&&k| k == kind).count()
                < self.rules.balance.star_war.reports
    }

    /// Бой и сторона звезды после суток: особые звёзды — бой 0; новости
    /// «звезда отбита»; дни присутствия; две враждующие стороны — бой (новость нападения); звезда своей фракции; своя
    /// сторона одна — бой 0; иначе бой держится и проверяется смена стороны — первая подошедшая ветка.
    fn star_side(&mut self, star: StarId, gone: &[ShipId]) {
        let Some(st) = self.stars.get(&star) else {
            return;
        };
        let research = self.ai.boss_turns.get(5).copied().unwrap_or(0);
        if (st.ai.constellation == FORBIDDEN_CONSTELLATION && !self.pirates_won_3())
            || i64::from(star) == research
            || st.ai.no_dominators
            || self.script_protects(star)
        {
            if let Some(st) = self.stars.get_mut(&star) {
                st.ai.battle = false;
            }
            return;
        }
        let p = self.presence_without(star, gone);
        let (b, control, faction) = (st.ai.battle, st.ai.control[0], st.ai.faction);
        let mut seen = st.ai.seen_days;
        let day = self.day as i32;
        let coalition_star = control == SIDE_COALITION && !faction;
        let mut news = Vec::new();
        // П. 1: бой шёл, коалиция есть, врага нет, а был вчера или сегодня — «доминаторы (пираты) отступили».
        if b && p.coalition && coalition_star {
            if !p.dominators && seen[0] >= day - 1 {
                news.push(25);
            }
            if !p.pirates && seen[1] >= day - 1 {
                news.push(28);
            }
        }
        // П. 2: дни присутствия.
        if p.dominators {
            seen[0] = day;
        }
        if p.pirates {
            seen[1] = day;
        }
        let war = (p.dominators && p.coalition)
            || (p.pirates && p.coalition)
            || (p.dominators && p.pirates)
            || (p.faction && !faction);
        // П. 3: нападение на звезду коалиции, где боя не было.
        if war && !b && coalition_star && p.coalition {
            news.push(if p.dominators { 24 } else { 27 });
        }
        // Своя сторона одна в своей звезде — бой кончился.
        let quiet = (control == SIDE_COALITION && !p.dominators && !p.pirates)
            || (control == SIDE_DOMINATORS && !p.coalition && !p.pirates)
            || (control == SIDE_PIRATES && !p.coalition && !p.dominators);
        let battle = if war {
            true
        } else if faction {
            p.coalition || p.pirates || p.dominators
        } else {
            !quiet && b
        };
        for kind in news {
            if self.battle_news_ok(star, kind) {
                let key = match kind {
                    24 => "GalaxyNews.Star.Kling.Attack",
                    25 => "GalaxyNews.Star.Kling.Lost",
                    27 => "GalaxyNews.Star.Pirates.Attack",
                    _ => "GalaxyNews.Star.Pirates.Lost",
                };
                let seed = self.stars.get(&star).map_or(0, |s| s.seed);
                let off = (self.day as i32 / self.rules.balance.star_war.period).wrapping_mul(seed);
                let subs = [("Star", self.star_name(star))];
                self.galaxy_news(kind, key, off, &subs, false);
            }
        }
        if let Some(st) = self.stars.get_mut(&star) {
            st.ai.battle = battle;
            st.ai.seen_days = seen;
        }
        // Конец боя без смены в звезде коалиции (пиратов) — игроку-не-пирату (игроку-пирату) «защищённые системы» +1 и
        // `DEFENDER`: в звезде он сам или его напарник.
        if b && quiet && !war && !faction && (control == SIDE_COALITION || control == SIDE_PIRATES)
        {
            let pirate = control == SIDE_PIRATES;
            let near = |id: ShipId| {
                let mut here = self.ships.in_star(star);
                here.any(|s| (s.id == id || s.ai.partner == id) && self.counted(s))
            };
            let side = |id: &ShipId| {
                let s = self.ships.get(id);
                s.is_some_and(|s| (s.owner == PIRATES) == pirate)
            };
            let mut who = self.ach_ships();
            who.retain(|id| side(id) && near(*id));
            for sid in who {
                self.ach_stat(sid, crate::achievements::Stat::Defended, 1);
            }
        }
        if war || faction || quiet {
            return;
        }
        // П. 5: военное событие рынка.
        if control == SIDE_COALITION && (p.dominators || p.pirates) {
            self.war_market_event(star);
        }
        // П. 6: смена стороны — первая подошедшая ветка.
        let to = if p.dominators && control != SIDE_DOMINATORS {
            Some(SIDE_DOMINATORS)
        } else if p.pirates && !self.pirates_won_3() && control != SIDE_PIRATES {
            Some(SIDE_PIRATES)
        } else if p.coalition && !self.coalition_beaten() && control != SIDE_COALITION {
            Some(SIDE_COALITION)
        } else {
            None
        };
        if let Some(to) = to {
            self.change_side(star, to);
        }
    }
}

impl World {
    fn war_market_event(&mut self, star: StarId) {
        let n = self.day;
        if n >= self.rules.balance.star_war.end {
            return;
        }
        let bounds = self.price_bounds();
        let days = self.event_days();
        let ids: Vec<PlanetId> = self
            .planets
            .iter()
            .filter(|(_, p)| p.star == star && (0..=4).contains(&p.owner))
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            let Some(p) = self.planets.get_mut(&id) else {
                continue;
            };
            let z = n.wrapping_mul(p.seed as u32).wrapping_mul(2311);
            if z % 101 >= self.rules.balance.star_war.threshold {
                continue;
            }
            let m = &mut p.econ.market;
            for (k, div) in [
                (6, self.rules.balance.star_war.scarcity_six),
                (1, self.rules.balance.star_war.scarcity_one),
                (0, self.rules.balance.star_war.scarcity_zero),
            ] {
                if n < div {
                    crate::econ::scarcity_with(
                        &self.rules.balance.economy.market,
                        &mut m[k],
                        &bounds[k],
                        Some(days),
                    );
                }
            }
            for (k, div) in [
                (3, self.rules.balance.star_war.surplus_three),
                (5, self.rules.balance.star_war.surplus_five),
                (7, self.rules.balance.star_war.surplus_seven),
            ] {
                if n < div {
                    crate::econ::surplus_with(
                        &self.rules.balance.economy.market,
                        &mut m[k],
                        &bounds[k],
                        Some(days),
                    );
                }
            }
        }
    }
}

/// Правила звезды без своих сторон.
fn side_rules(p: &mut Presence, control: u8, faction: bool) {
    if faction || control == SIDE_DOMINATORS {
        p.coalition |= p.neutral || p.to_coalition;
        p.pirates |= p.to_pirates;
        return;
    }
    if p.coalition || p.pirates {
        return;
    }
    if control == SIDE_PIRATES {
        if p.neutral || p.to_pirates || (p.dominators && p.to_coalition) {
            p.pirates = true;
        } else if p.to_coalition {
            p.coalition = true;
        }
    } else if p.neutral || p.to_coalition || (p.dominators && p.to_pirates) {
        p.coalition = true;
    } else if p.to_pirates {
        p.pirates = true;
    }
}
