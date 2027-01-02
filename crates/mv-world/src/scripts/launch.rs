use super::*;
use crate::ai::view::{
    LABEL_DOMINATOR, LABEL_MILITARY, LABEL_PIRATE, LABEL_RANGER, LABEL_TRANSPORT, OWNER_PIRATES,
    View,
};
use crate::birth::{Birth, CLAN_WARRIOR};
use mv_script::file::{SERVICE_VARS, ScrGroup, ScrNeed, ScrStar};
use mv_script::state::{ScriptItemRec, ScriptShipRec, ScriptStarRec, Template};

/// Короткие имена станций видов 6…13.
const STATION_NAMES: [&str; 8] = ["RC", "PB", "WB", "SB", "BK", "MC", "CB", "UB"];
/// Метка транклюкатора.
const LABEL_TRANCLUCATOR: u8 = 5;

/// Маска «задана» (бит 0) и бит `b`.
fn masked(mask: u32) -> bool {
    mask & 1 != 0
}

fn bit(mask: u32, b: u32) -> bool {
    b < 32 && mask & (1 << b) != 0
}

/// Владелец по маске: биты 1…8 — владельцы 0…7, бит 9 — владелец игрока; без бита 0 — 0…7.
fn owner_ok(mask: u32, owner: i32, player_owner: Option<i32>) -> bool {
    if !masked(mask) {
        return (0..=7).contains(&owner);
    }
    (0..=7).contains(&owner) && bit(mask, owner as u32 + 1)
        || (bit(mask, 9) && player_owner == Some(owner))
}

/// Раса или правление 0…4 по маске (биты 1…5).
fn small_ok(mask: u32, v: i32) -> bool {
    (0..=4).contains(&v) && (!masked(mask) || bit(mask, v as u32 + 1))
}

/// Экономика по маске: бит 1 — 0, бит 2 — 2, бит 3 — 1.
fn economy_ok(mask: u32, e: u8) -> bool {
    let b = match e {
        0 => 1,
        2 => 2,
        1 => 3,
        _ => return false,
    };
    !masked(mask) || bit(mask, b)
}

/// Бит серии `c` у вида доминатора `d` в маске видов.
fn dom_bit(d: u8, c: u8) -> u32 {
    let c = usize::from(c.min(2));
    match d {
        0..=5 => [7, 13, 19][c] + u32::from(d),
        6 => [26, 28, 30][c],
        _ => [27, 29, 31][c],
    }
}

// При входе нового рейнджера игрок уже выбран, но World::join ещё не
// присвоил ему номер. Это касается только запуска предыстории.
fn launch_player(w: &World, s: &Ship) -> bool {
    w.is_player_ship(s) || (w.start_background.is_some() && w.script_speaker == Some(s.id))
}

/// Вид корабля в счёте скрипта: 0 рейнджер, 1 воин, 2 пират, 3 транспорт, 4 лайнер, 5 дипломат, 6 доминатор,
/// 7 транклюкатор, 8 станция; доминатору — ещё (вид доминатора, серия).
fn script_kind(w: &World, s: &Ship) -> Option<(u8, Option<(u8, u8)>)> {
    if s.is_station() {
        return Some((8, None));
    }
    if launch_player(w, s) {
        return Some((0, None));
    }
    Some(match s.look.label {
        LABEL_RANGER => (0, None),
        LABEL_MILITARY => (1, None),
        LABEL_PIRATE => (2, None),
        LABEL_TRANSPORT => (3 + s.ai.sub_kind.min(2), None),
        LABEL_DOMINATOR => (6, Some(s.look.dominator.unwrap_or((1, 0)))),
        LABEL_TRANCLUCATOR => (7, None),
        _ => return None,
    })
}

/// Вид и серия по маске видов; `stations` — список имён станций непуст (вид 8).
fn kind_ok(mask: u32, stations: bool, k: u8, dom: Option<(u8, u8)>) -> bool {
    if !masked(mask) {
        return true;
    }
    match k {
        0..=5 => bit(mask, u32::from(k) + 1),
        6 => dom.is_some_and(|(d, c)| bit(mask, dom_bit(d, c))),
        7 => bit(mask, 25),
        8 => stations,
        _ => false,
    }
}

/// Имена станций списка (через запятую, без пробелов по краям).
fn station_names(list: &str) -> Vec<String> {
    list.split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

/// Кандидат в звезде: корабль списка звезды или воин гарнизона планеты.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cand {
    ship: ShipId,
    garrison: Option<PlanetId>,
}

/// Подобранные звёзды и планеты скрипта.
struct Picked {
    stars: Vec<StarId>,
    planets: Vec<Vec<PlanetId>>,
}

impl World {
    /// Первая загрузка шаблонов новой игры: список шаблонов — все файлы скриптов по имени
    /// (запусков 0, активной копии нет); общие переменные — `GRunFrom`, `GRunStar`, затем переменные прологов по порядку
    /// шаблонов (имя уже есть — пропуск).
    pub fn first_load_templates(&mut self) {
        self.ai.scripts.templates.clear();
        self.ai.scripts.globals = vec![
            Var {
                name: "GRunFrom".into(),
                value: Value::Int(0),
            },
            Var {
                name: "GRunStar".into(),
                value: Value::Dword(0),
            },
        ];
        let files: Vec<_> = self.script_code.keys().cloned().collect();
        self.extend_templates(&files);
    }

    /// При импорте .sav мод мог заменить уже работающий скрипт. Локальные
    /// переменные загружаются по имени в новый шаблон без исполнения Init. Ссылки из сейва уже переведены в script_refs.
    pub fn rebind_imported_scripts(&mut self, replaced: &std::collections::BTreeSet<String>) {
        for rec in &mut self.ai.scripts.scripts {
            if !replaced.contains(&rec.file) {
                continue;
            }
            let Some(code) = self.script_code.get(&rec.file) else {
                continue;
            };
            for star in &rec.stars {
                if !code.file.stars.iter().any(|s| s.name == star.name) {
                    self.script_log.push(format!(
                        "Warning.Script.GameLoad star not found: {} ({})",
                        star.name, rec.file
                    ));
                }
            }
            let mut locals = code.file.locals_with_service();
            if let Err(e) = super::libraries::auto(&self.cfg_main, &rec.file, &mut locals) {
                self.script_log.push(e);
                continue;
            }
            let mut restore = |saved: &mut Vec<Var>, mut vars: Vec<Var>, block: &[Stmt]| {
                Ctx::new(&mut vec![], &mut vars, &mut mv_script::StubHost::default())
                    .bind_init(block);
                // В .sav ячейка функции пуста. Само тело хранится в коде блока.
                let mut functions = Vec::new();
                mv_script::lang::funcs(block, &mut functions);
                for f in functions {
                    if !vars.iter().any(|v| v.name == f.name) {
                        vars.push(Var {
                            name: f.name.clone(),
                            value: Value::Empty,
                        });
                    }
                }
                for old in saved.drain(..) {
                    if let Some(slot) = vars.iter_mut().find(|v| v.name == old.name) {
                        if old.value != Value::Empty {
                            slot.value = old.value;
                        }
                    } else {
                        self.script_log.push(format!(
                            "Warning.Script.GameLoad variable not found: {}",
                            old.name
                        ));
                    }
                }
                *saved = vars;
            };
            restore(&mut rec.init_vars, locals, &code.init);
            restore(&mut rec.turn_vars, vec![], &code.turn);
        }
    }

    /// При подключении нового мода регистрация его пролога такая же, как в новой игре. Номера, запуски и значения из сохранения не меняются.
    pub fn add_script_templates(&mut self, files: &[String]) {
        self.extend_templates(files);
    }

    fn extend_templates(&mut self, files: &[String]) {
        let bindings = if let Some(block) = self.cfg_main.block("Data.Script") {
            block
                .params()
                .filter_map(|(name, value)| {
                    let key = value.split_once(',')?.1.trim();
                    files
                        .iter()
                        .any(|f| f == key)
                        .then(|| (name.to_string(), key.to_string()))
                })
                .collect::<Vec<_>>()
        } else {
            files
                .iter()
                .map(|file| {
                    (
                        file.strip_prefix("Script.").unwrap_or(file).to_string(),
                        file.clone(),
                    )
                })
                .collect()
        };
        let templates = &mut self.ai.scripts.templates;
        let globals = &mut self.ai.scripts.globals;
        for (name, ref file) in bindings {
            let Some(c) = self.script_code.get(file) else {
                continue;
            };
            // Общие переменные — из загруженного шаблона, и у шаблона, который мод заменил своим: `MS_Terron` мода ShuDomiks заводит `MS_Terron_Crack_Submodem`, его читает
            // `Mod_ShuDomiks` каждые сутки. Значения из сохранения не меняются.
            for v in &c.file.globals {
                if !globals.iter().any(|g| g.name == v.name) {
                    globals.push(v.clone());
                }
            }
            if templates.iter().any(|t| t.name == name) {
                continue;
            }
            templates.push(Template {
                name,
                runs: 0,
                last_day: 0,
                active: -1,
            });
        }
    }

    /// Исполнить код вне скрипта: общие переменные — галактики, свои — `locals`; итог — код вызвал `GRun()`.
    /// `ScriptRun` возвращает результат запуска сразу.
    pub(crate) fn run_loose(
        &mut self,
        code: &[mv_script::lang::Stmt],
        locals: &mut Vec<Var>,
    ) -> (bool, Option<String>) {
        let own = self.own_enter(usize::MAX);
        let mut globals = std::mem::take(&mut self.ai.scripts.globals);
        let mut host = Host {
            w: self,
            script: usize::MAX,
            code: Arc::new(compile_file(ScrFile::default())),
            pending: Vec::new(),
            cur: 0,
            pending_code: Vec::new(),
            dialog: None,
            grun: false,
            form_req: None,
        };
        let r = Ctx::new(&mut globals, locals, &mut host).run(code);
        let grun = host.grun;
        self.ai.scripts.globals = globals;
        self.own_leave(own);
        (grun, r.err().map(|e| e.to_string()))
    }

    pub(crate) fn script_binding(&self, name: &str) -> (i32, String) {
        self.cfg_main
            .block("Data.Script")
            .and_then(|b| b.get(name))
            .and_then(|v| v.split_once(','))
            .map(|(n, key)| (n.trim().parse().unwrap_or(0), key.trim().to_string()))
            .unwrap_or_else(|| (1, format!("Script.{name}")))
    }

    fn script_event(&mut self, event: &str) {
        if !self.ai.scripts_on {
            return;
        }
        let cfg = self.cfg_main.clone();
        let Some(block) = cfg.block(event) else {
            return;
        };
        for (name, body) in block.blocks() {
            if name == "0UtilityFunctionsLibInit" {
                self.prepare_utility_import();
            }
            let error = match compile(&body.code()) {
                Ok(code) => self.run_loose(&code, &mut Vec::new()).1,
                Err(e) => Some(e.to_string()),
            };
            if let Some(e) = error {
                self.script_log.push(format!("{event}.{name}: {e}"));
            }
        }
    }

    pub fn scripts_on_start(&mut self) {
        self.script_event("BV.OnStart");
    }

    pub fn scripts_on_load(&mut self) {
        for script in &mut self.ai.scripts.scripts {
            script.launch_class = 0;
        }
        self.script_event("BV.OnLoad");
    }

    pub fn scripts_on_save(&mut self) {
        self.script_event("BV.OnSave");
    }

    /// Исполнить текст скрипта вне скрипта (скрипт-строка `BV.OnStart`). Итог — текст разобрался.
    pub fn run_script_text(&mut self, text: &str) -> bool {
        let code = match compile(text) {
            Ok(c) => c,
            Err(e) => {
                self.script_log.push(format!("текст скрипта: {e}"));
                return false;
            }
        };
        if let (_, Some(e)) = self.run_loose(&code, &mut Vec::new()) {
            self.script_log.push(format!("текст скрипта: {e}"));
        }
        true
    }

    /// Глобальный запуск со звездой `star` и «входом» `entry`: `GRunFrom`, `GRunStar`; шаблоны
    /// без активного скрипта в порядке списка, перемешанные `2n` обменами по зерну генерации и дню; у каждого —
    /// общий код пролога (своя переменная `GScriptName`), вызвал `GRun()` — запуск с якорем `star` без планеты.
    pub fn global_launch(&mut self, star: StarId, entry: i32) {
        self.global_launch_except(star, entry, None);
    }

    /// На время всего пролога и запуска Player() указывает на участника события.
    /// Вложенный запуск возвращает прежнего собеседника, включая бой Келлера.
    pub(crate) fn player_launch(
        &mut self,
        sid: ShipId,
        star: StarId,
        entry: i32,
        skip: Option<&str>,
    ) {
        let old = self.script_speaker.replace(sid);
        self.global_launch_except(star, entry, skip);
        self.script_speaker = old;
    }

    /// Общая проверка мода разрешает один старт в начале галактики.
    /// В кооперативе вошедшему нужен свой Init, в том числе позднее 301-х суток.
    pub(crate) fn launch_background(
        &mut self,
        id: ShipId,
        star: StarId,
        class: &'static str,
        joining: bool,
    ) {
        const NAME: &str = "Mod_EvoNewBeginnings";
        let prev = self.start_background.replace(class);
        let speaker = self.script_speaker.replace(id);
        self.global_launch_except(star, 0, joining.then_some(NAME));
        if joining && !self.script_run_inner(star, 0, NAME, true, false) {
            self.script_log
                .push(format!("GRun {NAME}: не запустился для корабля {id}"));
        }
        self.script_speaker = speaker;
        self.start_background = prev;
    }

    fn global_launch_except(&mut self, star: StarId, entry: i32, skip: Option<&str>) {
        if !self.ai.scripts_on {
            return;
        }
        for (name, v) in [
            ("GRunFrom", Value::Int(entry)),
            ("GRunStar", Value::Dword(REF_STAR | star)),
        ] {
            if let Some(g) = self.ai.scripts.globals.iter_mut().find(|g| g.name == name) {
                g.value = v;
            }
        }
        let mut cand: Vec<String> = self
            .ai
            .scripts
            .templates
            .iter()
            .filter(|t| t.active < 0)
            .map(|t| t.name.clone())
            .collect();
        let guest = script_player(self).is_some_and(|s| self.story_guest(s));
        let n = cand.len() as u32;
        if n >= 2 {
            let g = self.ai.seed as u32;
            let d = self.day;
            for k in 0..2 * n {
                let i = g.wrapping_mul(d).wrapping_mul(k) % n;
                let j = g.wrapping_mul(d.wrapping_add(k)) % n;
                if i != j {
                    cand.swap(i as usize, j as usize);
                }
            }
        }
        for name in cand {
            // Порядок перемешивания остальных шаблонов остаётся тем же. Сюжет клана гостю запускает `clan_story.rs`.
            if Some(name.as_str()) == skip || guest && crate::clan_story::chapter(&name).is_some() {
                continue;
            }
            let (_, file) = self.script_binding(&name);
            let Some(c) = self.script_code.get(&file).cloned() else {
                continue;
            };
            if c.file.global_code.trim().is_empty() {
                continue;
            }
            let code = match compile(&c.file.global_code) {
                Ok(code) => code,
                Err(e) => {
                    self.script_log
                        .push(format!("ошибка в общем коде скрипта {file}: {e}"));
                    continue;
                }
            };
            let mut locals = vec![Var {
                name: "GScriptName".into(),
                value: Value::Str(name.clone()),
            }];
            let (grun, err) = self.run_loose(&code, &mut locals);
            if let Some(e) = err {
                self.script_log
                    .push(format!("ошибка в общем коде скрипта {file}: {e}"));
            }
            if grun && !self.script_run(star, 0, &name) {
                self.script_log
                    .push(format!("GRun {name}: запуск не удался"));
            }
        }
    }

    /// Владелец игрока скриптов (бит 9 масок владельцев).
    fn scr_player_owner(&self) -> Option<i32> {
        script_player(self)
            .and_then(|id| self.ships.get(&id))
            .map(|s| s.owner)
    }

    /// Таблица расстояний звезды `from`: звёзды с `Round(√(dx² + dy²))` в `f32`, порядок —
    /// обменами; элемент 0 — сама звезда.
    fn scr_star_table(&self, from: StarId) -> Vec<StarId> {
        let Some(a) = self.stars.get(&from) else {
            return Vec::new();
        };
        let mut t: Vec<(StarId, i32)> = self
            .stars
            .values()
            .map(|b| {
                let (dx, dy) = ((a.x - b.x) as f32, (a.y - b.y) as f32);
                (b.id, (dx * dx + dy * dy).sqrt().round_ties_even() as i32)
            })
            .collect();
        for i in 0..t.len().saturating_sub(1) {
            for j in i..t.len() {
                if t[j].1 < t[i].1 {
                    t.swap(i, j);
                }
            }
        }
        t.into_iter().map(|x| x.0).collect()
    }

    /// В звезде враги для «не брать звезду, где враги»: доминатор, пират-военный (положение 8) или корабль
    /// скрипта со «своей фракцией».
    fn scr_enemies(&self, z: StarId) -> bool {
        self.ships.values().any(|s| {
            s.star == z
                && !s.hyper
                && (s.look.label == LABEL_DOMINATOR
                    || s.ai.standing == 8
                    || self.own_script_faction(s.id))
        })
    }

    /// Планеты звезды скрипта `sp` в звезде `z`; `anchor` — планета-якорь у звезды 0. `None` — не нашлась.
    fn scr_planets(
        &self,
        sp: &ScrStar,
        z: StarId,
        anchor: Option<PlanetId>,
    ) -> Option<Vec<PlanetId>> {
        let star = self.stars.get(&z)?;
        let po = self.scr_player_owner();
        let half = self.kept_diameter(star) / 2.0;
        let mut out: Vec<PlanetId> = Vec::new();
        for (j, p) in sp.planets.iter().enumerate() {
            if j == 0
                && let Some(a) = anchor
            {
                out.push(a);
                continue;
            }
            if star.ai.faction {
                return None;
            }
            let min2 = (f64::from(p.orbit.0) / 100.0 * half).powi(2);
            let max2 = (f64::from(p.orbit.1) / 100.0 * half).powi(2);
            let mut found = None;
            for pid in &star.planets {
                let Some(q) = self.planets.get(pid) else {
                    continue;
                };
                if q.no_landing
                    || !small_ok(p.masks[0], q.race)
                    || !owner_ok(p.masks[1], q.owner, po)
                    || !economy_ok(p.masks[2], q.econ.economy)
                    || !small_ok(p.masks[3], i32::from(q.econ.government))
                    || out.contains(pid)
                {
                    continue;
                }
                let (x, y) = q.pos_at(0.0);
                let r2 = x * x + y * y;
                if r2 < min2 {
                    continue;
                }
                if r2 > max2 {
                    break;
                }
                found = Some(*pid);
                break;
            }
            out.push(found?);
        }
        Some(out)
    }

    /// Корабль кандидата (гарнизонный — из гарнизона).
    fn scr_cand_ship(&self, c: Cand) -> Option<&Ship> {
        match c.garrison {
            None => self.ships.get(&c.ship),
            Some(p) => self.garrison.get(&p)?.iter().find(|s| s.id == c.ship),
        }
    }

    /// Список кандидатов звезды: корабли списка звезды без запрещённых и (кроме игрока и боссов) по строгим
    /// проверкам; затем списки своих военных её планет — где бы те ни были и без строгих проверок.
    fn scr_candidates(&self, z: StarId) -> Vec<Cand> {
        let Some(star) = self.stars.get(&z) else {
            return Vec::new();
        };
        let safe2 = star.safe_radius * star.safe_radius;
        let in_group = |id: ShipId| self.ai.groups.iter().any(|g| g.ships.contains(&id));
        // Игрок может быть привязан к многим скриптам, по одной привязке на скрипт.
        let scripted = |id: ShipId| {
            Some(id) != script_player(self) && self.ai.script_ships.iter().any(|x| x.ship == id)
        };
        let mut list: Vec<&Ship> = self.ships.values().filter(|s| s.star == z).collect();
        list.sort_by_key(|s| (s.list_pos, s.id));
        let mut out = Vec::new();
        for s in &list {
            if in_group(s.id)
                || scripted(s.id)
                || s.ai.script_absolute != 0
                || (s.look.label == LABEL_TRANCLUCATOR && s.ai.partner != 0)
            {
                continue;
            }
            let strict = !launch_player(self, s) && !self.ai.bosses.contains(&s.id);
            if strict {
                let station = s.is_station();
                let hull = s
                    .gear
                    .equipment
                    .iter()
                    .find(|i| i.kind == crate::speed::HULL);
                let weak = hull
                    .is_some_and(|h| h.hp < h.size / self.rules.balance.script_events.weak_divisor);
                let enemy_here = s.ai.enemy != 0 && self.enemy_star(s.ai.enemy) == Some(z);
                let open = s.planet.is_none() && s.docked.is_none();
                let held = list
                    .iter()
                    .any(|x| x.id != s.id && (x.ai.enemy == s.id || x.ai.partner == s.id));
                if s.hyper
                    || (!station && (enemy_here || s.ai.partner != 0 || weak))
                    || (open && safe2 > s.x * s.x + s.y * s.y)
                    || held
                {
                    continue;
                }
            }
            out.push(Cand {
                ship: s.id,
                garrison: None,
            });
        }
        for pid in &star.planets {
            for &id in self.military_order.get(pid).into_iter().flatten() {
                let home = self.garrison.get(pid);
                let guard = home.and_then(|l| l.iter().find(|s| s.id == id));
                let Some(g) = guard.or_else(|| self.ships.get(&id)) else {
                    continue;
                };
                let hull = g
                    .gear
                    .equipment
                    .iter()
                    .find(|i| i.kind == crate::speed::HULL);
                if scripted(g.id)
                    || g.ai.script_absolute != 0
                    || out.iter().any(|c| c.ship == g.id)
                    || hull.is_some_and(|h| {
                        h.hp < h.size / self.rules.balance.script_events.weak_divisor
                    })
                {
                    continue;
                }
                out.push(Cand {
                    ship: g.id,
                    garrison: guard.map(|_| *pid),
                });
            }
        }
        out
    }

    /// Корабль годится: для группы (`group` — планета группы и наибольшее удаление) или для требования к
    /// кораблям в звезде (`group` = `None`).
    fn scr_ship_fits(
        &self,
        v: &View,
        n: &ScrNeed,
        s: &Ship,
        group: Option<(PlanetId, i32)>,
    ) -> bool {
        let player = launch_player(self, s);
        let boss = self.ai.bosses.contains(&s.id);
        if self.ai.groups.iter().any(|g| g.ships.contains(&s.id))
            || !owner_ok(n.owners, s.owner, self.scr_player_owner())
        {
            return false;
        }
        let Some((k, dom)) = script_kind(self, s) else {
            return false;
        };
        let names = station_names(&n.stations);
        if !kind_ok(n.kinds, !names.is_empty(), k, dom) {
            return false;
        }
        if k == 8 && masked(n.kinds) {
            // Можно пристыковаться (нет `NoLanding`); имя — особый ключ названия типа, иначе короткое имя вида.
            let ok = (6..=13).contains(&s.ship_type)
                && !s.ai.no_landing
                && names.iter().any(|x| {
                    if s.ai.type_key.is_empty() {
                        *x == STATION_NAMES[(s.ship_type - 6) as usize]
                    } else {
                        *x == s.ai.type_key
                    }
                });
            if !ok {
                return false;
            }
        }
        match group {
            Some(_) if player => return false,
            None if n.only_player && !player => return false,
            _ => {}
        }
        if (group.is_none() || !boss)
            && (n.speed.0 != 0 || n.speed.1 != 0)
            && !(f64::from(n.speed.0)..=f64::from(n.speed.1)).contains(&s.speed)
        {
            return false;
        }
        let weapons =
            s.gear.equipment.iter().any(|i| {
                (crate::speed::WEAPON_FIRST..=crate::speed::WEAPON_LAST).contains(&i.kind)
            });
        if (n.weapon == 1 && !weapons) || (n.weapon == 2 && weapons) {
            return false;
        }
        if n.hook > 0
            && !s
                .gear
                .equipment
                .iter()
                .any(|i| i.kind == 48 && i32::from(i.tech) >= n.hook)
        {
            return false;
        }
        if (n.free > 0 || !player || group.is_some()) && crate::ai::items::free_space(s) < n.free {
            return false;
        }
        if k == 0 {
            // Статусы торговца, воина, пирата (карьеры: торговец, пират, воин).
            let c = s.ai.career;
            let st = [c[0], c[2], c[1]];
            for (i, x) in st.iter().enumerate() {
                let (lo, hi) = (n.statuses[2 * i], n.statuses[2 * i + 1]);
                if (lo != 0 || hi != 0) && !(lo..=hi).contains(&i32::from(*x)) {
                    return false;
                }
            }
        }
        if let Some((pid, dist)) = group
            && dist < 10_000
            && s.planet != Some(pid)
        {
            if dist == 0 {
                return false;
            }
            let (Some(p), Some(_)) = (self.planets.get(&pid), self.stars.get(&s.star)) else {
                return false;
            };
            let (px, py) = p.pos_at(0.0);
            let (sx, sy) = match s.planet.and_then(|q| self.planets.get(&q)) {
                Some(q) => q.pos_at(0.0),
                None => (s.x, s.y),
            };
            if (px - sx).powi(2) + (py - sy).powi(2) > f64::from(dist).powi(2) {
                return false;
            }
        }
        if n.strength.0 != 0.0 || n.strength.1 != 0.0 {
            let best = self.ai.max_strength;
            let x = if best > 0.0 {
                crate::ai::power::strength(v, s) / best
            } else {
                0.0
            };
            if !(f64::from(n.strength.0)..=f64::from(n.strength.1)).contains(&x) {
                return false;
            }
        }
        true
    }

    /// Звезда `z` годится звездой скрипта `k`: враги, условия расстояний до уже назначенных, планеты,
    /// требования к кораблям. Итог — её планеты.
    fn scr_star_fits(
        &self,
        sp: &ScrStar,
        z: StarId,
        assigned: &[StarId],
        anchor: Option<PlanetId>,
    ) -> Option<Vec<PlanetId>> {
        if sp.no_enemies && self.scr_enemies(z) {
            return None;
        }
        for &(other, lo, hi, hole) in &sp.distances {
            let Some(&o) = usize::try_from(other).ok().and_then(|i| assigned.get(i)) else {
                continue;
            };
            if o == z {
                continue;
            }
            if hole
                && !self
                    .holes
                    .values()
                    .any(|h| (h.star1 == z && h.star2 == o) || (h.star1 == o && h.star2 == z))
            {
                return None;
            }
            if lo > 0 || hi < 150 {
                let (Some(a), Some(b)) = (self.stars.get(&z), self.stars.get(&o)) else {
                    return None;
                };
                let d2 = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).round_ties_even();
                if d2 < f64::from(lo).powi(2) || d2 > f64::from(hi).powi(2) {
                    return None;
                }
            }
        }
        let planets = self.scr_planets(sp, z, anchor)?;
        if !sp.needs.is_empty() {
            let mut cand = self.scr_candidates(z);
            if cand.len() < sp.needs.len() {
                return None;
            }
            let v = View::new(self);
            for n in &sp.needs {
                for _ in 0..n.count.max(0) {
                    let i = cand.iter().position(|c| {
                        self.scr_cand_ship(*c)
                            .is_some_and(|s| self.scr_ship_fits(&v, n, s, None))
                    })?;
                    cand.remove(i);
                }
            }
        }
        Some(planets)
    }

    /// Подбор звёзд и планет: поиск в глубину по порядку описания.
    fn scr_pick_stars(
        &self,
        stars: &[ScrStar],
        consts: i32,
        anchor: StarId,
        anchor_planet: Option<PlanetId>,
    ) -> Option<Picked> {
        let mut p = Picked {
            stars: Vec::new(),
            planets: Vec::new(),
        };
        // Число созвездий — из `.scr` мода: предел от опечатки.
        let mut cmap: Vec<Option<u32>> = vec![None; consts.clamp(0, 256) as usize];
        let constellation = |z: StarId| self.stars.get(&z).map_or(0, |s| s.ai.constellation);
        let first = stars.first()?;
        if stars.len() > self.stars.len() || stars.len() > 256 {
            return None;
        }
        // Не расходовать бюджет на перестановки, если нет кандидата даже без связей с соседями.
        let mut budget = 1_000_000usize;
        for sp in stars.iter().skip(1) {
            let mut found = false;
            for &z in self.stars.keys().filter(|&&z| z != anchor) {
                budget = budget.checked_sub(1)?;
                if self.scr_star_fits(sp, z, &[], None).is_some() {
                    found = true;
                    break;
                }
            }
            if !found {
                return None;
            }
        }
        if let Some(c) = usize::try_from(first.constellation)
            .ok()
            .filter(|c| *c < cmap.len())
        {
            cmap[c] = Some(constellation(anchor));
        }
        let pl = self.scr_star_fits(first, anchor, &[anchor], anchor_planet)?;
        p.stars.push(anchor);
        p.planets.push(pl);
        let table = self.scr_star_table(anchor);
        self.scr_pick_from(stars, 1, &mut p, &mut cmap, &table, &mut budget)
            .then_some(p)
    }

    fn scr_pick_from(
        &self,
        stars: &[ScrStar],
        k: usize,
        p: &mut Picked,
        cmap: &mut Vec<Option<u32>>,
        table: &[StarId],
        budget: &mut usize,
    ) -> bool {
        let Some(sp) = stars.get(k) else {
            return true;
        };
        let constellation = |z: StarId| self.stars.get(&z).map_or(0, |s| s.ai.constellation);
        let slot = usize::try_from(sp.constellation)
            .ok()
            .filter(|c| *c < cmap.len());
        let list: Vec<StarId> = match slot.map(|c| cmap[c]) {
            None => table.to_vec(),
            Some(None) => {
                let used: Vec<u32> = cmap.iter().flatten().copied().collect();
                self.stars
                    .keys()
                    .copied()
                    .filter(|z| !used.contains(&constellation(*z)))
                    .collect()
            }
            Some(Some(c)) => self
                .stars
                .keys()
                .copied()
                .filter(|z| constellation(*z) == c)
                .collect(),
        };
        for z in list {
            if *budget == 0 {
                return false;
            }
            *budget -= 1;
            if p.stars.contains(&z) || (sp.no_enemies && self.scr_enemies(z)) {
                continue;
            }
            let set = slot.is_some_and(|c| cmap[c].is_none());
            if set && let Some(c) = slot {
                cmap[c] = Some(constellation(z));
            }
            p.stars.push(z);
            if let Some(pl) = self.scr_star_fits(sp, z, &p.stars, None) {
                p.planets.push(pl);
                if self.scr_pick_from(stars, k + 1, p, cmap, table, budget) {
                    return true;
                }
                p.planets.pop();
            }
            p.stars.pop();
            if set && let Some(c) = slot {
                cmap[c] = None;
            }
        }
        false
    }

    /// Порождение корабля планетой группы: владелец и вид — тяги генератора планеты,
    /// временно владелец и раса планеты и серия звезды, рождение по виду, подгонка, возврат. `None` — не удалось.
    fn script_spawn(&mut self, pid: PlanetId, g: &ScrGroup) -> Option<ShipId> {
        let p = self.planets.get(&pid)?.clone();
        let mut rng = crate::ai::rng::ShipRng(p.ai.rng);
        let po = self.scr_player_owner();
        let owners: Vec<i32> = (0..=7).filter(|&o| owner_ok(g.owners, o, po)).collect();
        let owner = if owners.contains(&p.owner) {
            p.owner
        } else {
            let n = rng.int(1, owners.len().max(1) as i32);
            *owners.get(usize::try_from(n - 1).unwrap_or(0))?
        };
        let names = !station_names(&g.stations).is_empty();
        let mut kinds: Vec<(u8, Option<(u8, u8)>)> = Vec::new();
        for k in 0..=8u8 {
            if k == 6 {
                for d in 0..=7u8 {
                    for c in 0..=2u8 {
                        if kind_ok(g.kinds, names, 6, Some((d, c))) {
                            kinds.push((6, Some((d, c))));
                        }
                    }
                }
            } else if kind_ok(g.kinds, names, k, None) {
                kinds.push((k, None));
            }
        }
        let n = rng.int(1, kinds.len().max(1) as i32);
        if let Some(q) = self.planets.get_mut(&pid) {
            q.ai.rng = rng.0;
        }
        let (k, dom) = *kinds.get(usize::try_from(n - 1).unwrap_or(0))?;
        let birth = match (k, dom) {
            (0, _) => Some(Birth::Ranger),
            // Воин пиратской планеты — пират клана, как у `BuyWarrior`: свой бюджет и подвид.
            (1, _) if owner == OWNER_PIRATES => Some(Birth::Pirate {
                clan: true,
                kind: CLAN_WARRIOR,
                percent: 100,
            }),
            (1, _) => Some(Birth::Warrior { flagship: false }),
            (2, _) => Some(Birth::Pirate {
                clan: owner == 7,
                kind: 0,
                percent: 100,
            }),
            (3..=5, _) => Some(Birth::TraderOf(k - 3)),
            (6, Some((d, c))) if d > 0 => Some(Birth::Dominator { kind: d, series: c }),
            // Вид 7 создаётся планетой без хозяина-корабля.
            (7, _) => None,
            _ => {
                self.script_log.push(format!(
                    "порождение группы {}: вид {k} {dom:?} не порождается",
                    g.name
                ));
                return None;
            }
        };
        let race = if (0..=4).contains(&owner) {
            owner
        } else {
            p.race
        };
        let replaced = (owner, race) != (p.owner, p.race);
        let series_was = self.stars.get(&p.star).map(|s| s.ai.control[2]);
        if let Some(q) = self.planets.get_mut(&pid) {
            (q.owner, q.race) = (owner, race);
        }
        if let (Some((_, c)), Some(st)) = (dom, self.stars.get_mut(&p.star)) {
            st.ai.control[2] = c;
        }
        // Создание по виду (п. 5): мин. уровень захвата > 0, а места под захват у корабля нет — корабль выбрасывается,
        // создание повторяется (номер и тяги уже потрачены). Каждые 50 попыток технический уровень галактики +1 (до 8,
        // [`World::tech_add`]); после — прежний. На уровне 8 после 50 попыток остаётся последний корабль.
        let tech_was = self.tech_add;
        let mut tries = 0;
        let id = loop {
            let planet = self.planets.get(&pid)?.clone();
            let mut prng = crate::ai::rng::ShipRng(planet.ai.rng);
            let id = match birth {
                Some(kind) => self.birth_in_group(&planet, &mut prng, kind),
                None => self.buy_tranclucator(pid, true),
            };
            if let Some(q) = self.planets.get_mut(&pid) {
                q.ai.rng = prng.0;
            }
            tries += 1;
            let made = self
                .ships
                .get(&id)
                .or_else(|| self.garrison.values().flatten().find(|s| s.id == id));
            let no_hook = g.need.hook > 0 && made.is_some_and(|s| !self.has_slot(s, 3));
            if !no_hook {
                break id;
            }
            if tries % self.rules.balance.script_events.tech_attempts == 0 {
                if crate::shopdata::tech_level(self) >= 8 {
                    break id;
                }
                self.tech_add += 1;
            }
            self.forget_kind(id);
            self.forget_refs(id);
            self.ships.remove(&id);
            for list in self.garrison.values_mut() {
                list.retain(|s| s.id != id);
            }
            if let Some(list) = self.military_order.get_mut(&pid) {
                list.retain(|&ship| ship != id);
            }
        };
        self.tech_add = tech_was;
        // Подгонка, 11 раз: деньги планеты += малая сумма по владельцу, захват, скорость, сила и
        // оружие; владелец нового захвата — (временный) владелец планеты.
        let small = self.galaxy_money(crate::money::Size::Small, owner.clamp(0, 7) as u8);
        for _ in 0..self.rules.balance.script_events.fit_steps {
            if let Some(q) = self.planets.get_mut(&pid) {
                q.econ.money =
                    (i64::from(q.econ.money) + small).clamp(0, i64::from(u32::MAX)) as u32;
            }
            self.spawn_fit_step(id, &g.need, owner.clamp(0, 7) as u8);
        }
        if let Some(q) = self.planets.get_mut(&pid) {
            q.owner = p.owner;
            q.race = p.race;
        }
        if let (Some(c), Some(st)) = (series_was, self.stars.get_mut(&p.star)) {
            st.ai.control[2] = c;
        }
        let ship = self.ships.get(&id).cloned().or_else(|| {
            self.garrison
                .values()
                .flatten()
                .find(|s| s.id == id)
                .cloned()
        })?;
        let lack = g.need.free - crate::ai::items::free_space(&ship);
        if lack > 0 {
            let fix = |s: &mut Ship| {
                if let Some(h) = s
                    .gear
                    .equipment
                    .iter_mut()
                    .find(|i| i.kind == crate::speed::HULL)
                {
                    h.size += lack;
                    h.hp = h.size;
                }
            };
            if let Some(s) = self.ships.get_mut(&id) {
                fix(s);
            }
            for s in self.garrison.values_mut().flatten().filter(|s| s.id == id) {
                fix(s);
            }
        }
        // Дом (п. 9) — только если владелец или раса планеты подменялись: первая планета с владельцем корабля по звёздам
        // от ближней к дальней, внутри звезды — по списку, иначе эта. Воин переходит в конец списка «своих военных» дома; стоит он по-прежнему на планете рождения — в её звезде, где бы ни был дом.
        if replaced {
            let own = ship.owner;
            let home = self
                .scr_star_table(p.star)
                .iter()
                .filter_map(|z| self.stars.get(z))
                .flat_map(|z| z.planets.iter().copied())
                .find(|q| self.planets.get(q).is_some_and(|q| q.owner == own))
                .unwrap_or(pid);
            let here = self.garrison.get_mut(&pid);
            if let Some(s) = (self.ships.get_mut(&id))
                .or_else(|| here.and_then(|l| l.iter_mut().find(|s| s.id == id)))
            {
                s.ai.home = home;
            }
            if let Some(list) = self.military_order.get_mut(&pid)
                && let Some(i) = list.iter().position(|&x| x == id)
            {
                list.remove(i);
                self.military_order.entry(home).or_default().push(id);
            }
        }
        Some(id)
    }

    /// Один шаг подгонки порождённого `id`: захват (уровень ≥ мин. — продаётся; новый размера 40
    /// уровня = мин.), скорость < мин. — улучшение случайного снаряжения, оружие 1 и доля силы < мин. — улучшение, и ещё
    /// одно, если новая доля всё ещё < мин.; оружие 1 и доля > макс. — продажа первого надетого орудия (если их больше
    /// одного), затем надетой защиты, оружие 2 — продажа всех надетых орудий. Продажа — по остаточной цене, деньги
    /// кораблю; тяги — генератор корабля.
    pub(crate) fn spawn_fit_step(
        &mut self,
        id: ShipId,
        need: &mv_script::file::ScrNeed,
        owner: u8,
    ) {
        use crate::speed::{WEAPON_FIRST, WEAPON_LAST};
        let in_ships = self.ships.contains_key(&id);
        let Some(mut s) = self.ships.get(&id).cloned().or_else(|| {
            self.garrison
                .values()
                .flatten()
                .find(|s| s.id == id)
                .cloned()
        }) else {
            return;
        };
        let hook_id = (need.hook > 0).then(|| self.take_item_id());
        let mut rng = crate::ai::rng::ShipRng(s.ai.rng);
        {
            let v = View::new(self);
            let trade = crate::ai::buy::skill(&v, &s, 3);
            let sell = |s: &mut Ship, i: usize| {
                let it = s.gear.equipment.remove(i);
                let r = crate::ai::buy::residual_with(&v.w.rules.balance.factors, &it, trade);
                s.ai.money = (i64::from(s.ai.money) + r).clamp(0, i64::from(u32::MAX)) as u32;
                crate::ai::buy::note_sale(&v, s, &it);
            };
            if let Some(hid) = hook_id {
                if let Some(i) = s
                    .gear
                    .equipment
                    .iter()
                    .position(|i| i.kind == crate::ai::view::HOOK && i.installed)
                {
                    if i32::from(s.gear.equipment[i].tech) >= need.hook {
                        sell(&mut s, i);
                    } else {
                        s.gear.equipment[i].installed = false;
                    }
                }
                let it = crate::birth::gear(
                    &v,
                    crate::ai::view::HOOK,
                    0,
                    need.hook.clamp(1, 8),
                    self.rules.balance.script_events.hook_size,
                    owner,
                    hid,
                );
                s.gear.equipment.push(it);
            }
            if v.w.formula_speed(&s) < f64::from(need.speed.0) {
                crate::ai::progress::improve_pass(&v, &mut s, &mut rng);
            }
            // Доля силы считается заново после каждого улучшения и продажи.
            let share = |s: &Ship| crate::ai::progress::strength_share(&v, s);
            for _ in 0..2 {
                if need.weapon == 1 && share(&s) < f64::from(need.strength.0) {
                    crate::ai::progress::improve_pass(&v, &mut s, &mut rng);
                }
            }
            let weapons = |s: &Ship| -> Vec<usize> {
                (0..s.gear.equipment.len())
                    .filter(|&i| {
                        let it = &s.gear.equipment[i];
                        it.installed && (WEAPON_FIRST..=WEAPON_LAST).contains(&it.kind)
                    })
                    .collect()
            };
            if need.weapon == 1 && share(&s) > f64::from(need.strength.1) {
                let w = weapons(&s);
                if w.len() > 1 {
                    sell(&mut s, w[0]);
                }
                if share(&s) > f64::from(need.strength.1)
                    && let Some(i) =
                        (s.gear.equipment.iter()).position(|i| i.installed && i.kind == 49)
                {
                    sell(&mut s, i);
                }
            }
            if need.weapon == 2 {
                for i in weapons(&s).into_iter().rev() {
                    sell(&mut s, i);
                }
            }
        }
        s.ai.rng = rng.0;
        World::sync_hull_look(&mut s);
        s.speed = self.formula_speed(&s);
        let log = std::mem::take(&mut s.ai.wear_log);
        if in_ships {
            self.ships.insert(id, s);
        } else if let Some(x) = self.garrison.values_mut().flatten().find(|x| x.id == id) {
            *x = s;
        }
        self.sale_events(id, &log);
    }

    /// Один корабль группы `g`: первый годный из кандидатов `cand` (звезды планеты группы `pid`), иначе
    /// порождение планетой группы. Воин из гарнизона вносится в список звезды, без «взлёта». `None` — не набрался.
    fn scr_one_ship(
        &mut self,
        g: &ScrGroup,
        pid: Option<PlanetId>,
        cand: &mut Vec<Cand>,
    ) -> Option<ShipId> {
        let found = {
            let v = View::new(self);
            cand.iter().position(|c| {
                self.scr_cand_ship(*c).is_some_and(|s| {
                    self.scr_ship_fits(&v, &g.need, s, pid.map(|p| (p, g.max_dist)))
                })
            })
        };
        Some(match found {
            Some(i) => {
                let c = cand.remove(i);
                if let Some(p) = c.garrison {
                    crate::ai::galaxy::enlist_from_garrison(self, p, c.ship);
                }
                c.ship
            }
            None => {
                let id = pid.and_then(|p| self.script_spawn(p, g))?;
                if !self.ships.contains_key(&id) {
                    let at = self
                        .garrison
                        .iter()
                        .find(|(_, l)| l.iter().any(|s| s.id == id))
                        .map(|(p, _)| *p);
                    if let Some(p) = at {
                        crate::ai::galaxy::enlist_from_garrison(self, p, id);
                    }
                }
                id
            }
        })
    }

    /// Баланс группы `g1` против `g2`: `Σ Шанс(A→B) / n₂²` по кораблям групп в `ships` без игрока (`f32`).
    /// `Ok(None)` — группа 2 пуста при непустой группе 1 (вне любых границ); `Err` — у корабля группы 1 прочность < 1.
    fn scr_balance(
        &self,
        ships: &[ScriptShipRec],
        player: Option<ShipId>,
        (g1, g2): (i32, i32),
    ) -> Result<Option<f32>, ()> {
        let of = |g: i32| -> Vec<&Ship> {
            ships
                .iter()
                .filter(|r| r.group == g && Some(r.ship) != player)
                .filter_map(|r| self.ships.get(&r.ship))
                .collect()
        };
        let (a, b) = (of(g1), of(g2));
        if a.is_empty() {
            return Ok(Some(0.0));
        }
        if b.is_empty() {
            return Ok(None);
        }
        let hp_low = |s: &Ship| {
            s.gear
                .equipment
                .iter()
                .find(|i| i.kind == crate::speed::HULL)
                .is_some_and(|h| h.hp < 1)
        };
        if a.iter().any(|s| hp_low(s)) {
            return Err(());
        }
        let v = View::new(self);
        let mut sum = 0f32;
        for x in &a {
            for y in &b {
                sum += crate::ai::power::chance(&v, x, y) as f32;
            }
        }
        let n2 = b.len() as f32;
        Ok(Some(sum / (n2 * n2)))
    }

    /// Добор групп по балансу: по записям от первой — участвующая (границы заданы) с балансом меньше мин. даёт
    /// кандидата группу 1, больше макс. — группу 2; кандидат с числом кораблей меньше своего макс. — выбран, в него
    /// один корабль (кандидаты звезды планеты группы заново, иначе порождение), и снова с первой записи. Затем каждая
    /// участвующая запись — в границах, иначе запуск не удался (`false`).
    fn scr_balance_groups(
        &mut self,
        groups: &[ScrGroup],
        rels: &[mv_script::file::ScrRelation],
        planet_of: &dyn Fn(&str) -> Option<PlanetId>,
        ships: &mut Vec<ScriptShipRec>,
    ) -> bool {
        let player = script_player(self);
        let on: Vec<&mv_script::file::ScrRelation> = rels
            .iter()
            .filter(|r| r.min > 0.0 || r.max < 1000.0)
            .collect();
        if on.is_empty() {
            return true;
        }
        let count = |ships: &[ScriptShipRec], g: i32| {
            ships
                .iter()
                .filter(|r| r.group == g && Some(r.ship) != player)
                .count() as i32
        };
        loop {
            let mut pick = None;
            for r in &on {
                let side = match self.scr_balance(ships, player, (r.g1, r.g2)) {
                    Err(()) => return false,
                    Ok(Some(b)) if b < r.min => r.g1,
                    Ok(Some(b)) if b > r.max => r.g2,
                    // «Не число» сравнивается как «меньше мин.».
                    Ok(None) => r.g1,
                    Ok(Some(_)) => continue,
                };
                let Some(g) = usize::try_from(side).ok().and_then(|i| groups.get(i)) else {
                    continue;
                };
                if count(ships, side) < g.count.1 {
                    pick = Some((side, g));
                    break;
                }
            }
            let Some((gi, g)) = pick else {
                break;
            };
            if ships.len() >= mv_script::file::MAX_GROUP_SHIPS {
                return false;
            }
            let pid = planet_of(&g.planet);
            let star = pid.and_then(|p| self.planets.get(&p)).map(|p| p.star);
            let mut cand = star.map_or_else(Vec::new, |z| self.scr_candidates(z));
            cand.retain(|c| !ships.iter().any(|s| s.ship == c.ship));
            let Some(id) = self.scr_one_ship(g, pid, &mut cand) else {
                return false;
            };
            ships.push(ScriptShipRec {
                group: gi,
                ship: id,
                state: g.state,
                ..Default::default()
            });
        }
        on.iter().all(|r| {
            matches!(self.scr_balance(ships, player, (r.g1, r.g2)), Ok(Some(b)) if b >= r.min && b <= r.max)
        })
    }

    /// Корабли групп: по группам — первые годные кандидаты звезды планеты группы, иначе порождение; игрок —
    /// последним при «в группе игрок». Воин из гарнизона выходит в список звезды. `None` — корабль не набрался.
    fn scr_group_ships(
        &mut self,
        groups: &[ScrGroup],
        planet_of: &dyn Fn(&str) -> Option<PlanetId>,
    ) -> Option<Vec<ScriptShipRec>> {
        let mut ships = Vec::new();
        let player = script_player(self);
        for (gi, g) in groups.iter().enumerate() {
            let need = usize::try_from(g.count.0.max(0)).unwrap_or(0);
            let need = if g.player {
                need.saturating_sub(1)
            } else {
                need
            };
            let pid = planet_of(&g.planet);
            let star = pid.and_then(|p| self.planets.get(&p)).map(|p| p.star);
            let mut cand = star.map_or_else(Vec::new, |z| self.scr_candidates(z));
            cand.retain(|c| !ships.iter().any(|s: &ScriptShipRec| s.ship == c.ship));
            for _ in 0..need {
                let id = self.scr_one_ship(g, pid, &mut cand)?;
                ships.push(ScriptShipRec {
                    group: gi as i32,
                    ship: id,
                    state: g.state,
                    ..Default::default()
                });
            }
            if g.player
                && let Some(p) = player
            {
                ships.push(ScriptShipRec {
                    group: gi as i32,
                    ship: p,
                    state: g.state,
                    ..Default::default()
                });
            }
        }
        Some(ships)
    }

    /// Запуск скрипта `name` в звезде `star` с планетой-якорем `planet`. Нет файла
    /// или подбор не удался — `false`, записи скрипта нет.
    pub(crate) fn script_run(&mut self, star: StarId, planet: PlanetId, name: &str) -> bool {
        self.script_run_inner(star, planet, name, false, false)
    }

    /// Запуск с записью у шаблона: удача — после всего запуска число
    /// запусков +1 и день; неудача нового запуска — шаблон без номера активного скрипта, даже если прежний экземпляр ещё
    /// работает; неудача перезапуска ничего не меняет.
    fn script_run_inner(
        &mut self,
        star: StarId,
        planet: PlanetId,
        name: &str,
        personal: bool,
        bind: bool,
    ) -> bool {
        // Та же проверка, что при подборе места ниже: запущенный скрипт с этим ключом файла.
        let known = !personal && self.ai.scripts.scripts.iter().any(|s| s.file == name);
        let mut binding = None;
        let ok = self.script_launch(star, planet, name, personal, 0, &mut binding);
        if bind && binding.is_some() && self.current_script.is_some() {
            self.current_script = binding;
        }
        let day = self.day as i32;
        let templates = &mut self.ai.scripts.templates;
        if let Some(t) = templates.iter_mut().find(|t| t.name == name) {
            if ok {
                t.runs = t.runs.saturating_add(1);
                t.last_day = day;
            } else if !known {
                t.active = -1;
            }
        }
        ok
    }

    /// Запуск за одного игрока `owner`: запись шаблона — про общий запуск, её он не трогает.
    /// `Player()` на время запуска — уже он.
    pub(crate) fn script_run_for(
        &mut self,
        star: StarId,
        planet: PlanetId,
        name: &str,
        owner: ShipId,
        bind: bool,
    ) -> bool {
        let mut binding = None;
        let ok = self.script_launch(star, planet, name, true, owner, &mut binding);
        if bind && binding.is_some() && self.current_script.is_some() {
            self.current_script = binding;
        }
        ok
    }

    fn script_launch(
        &mut self,
        star: StarId,
        planet: PlanetId,
        name: &str,
        personal: bool,
        owner: ShipId,
        binding: &mut Option<usize>,
    ) -> bool {
        let (launch_class, file) = self.script_binding(name);
        // Предыстория имеет собственные переменные и привязку к игроку.
        // Старая копия нужна до кода Turn (у контрабандиста — до 303-х суток).
        let replace = self
            .ai
            .scripts
            .scripts
            .iter()
            .position(|s| !personal && s.file == name);
        if replace.is_some_and(|i| !self.ai.scripts.scripts[i].ships.is_empty())
            || self.script_running.len() >= 64
        {
            return false;
        }
        let Some(c) = self.script_code.get(&file).cloned() else {
            return false;
        };
        let f = &c.file;
        if !mv_script::file::group_sizes_valid(&f.groups) {
            self.script_log
                .push(format!("ScriptRun {name}: неверное число кораблей групп"));
            return false;
        }
        let mut init_vars = f.locals.clone();
        if let Err(e) = super::libraries::auto(&self.cfg_main, &file, &mut init_vars) {
            self.script_log
                .push(format!("ошибка загрузки скрипта {file}: {e}"));
            return false;
        }
        // Подбор уже начался. При неудаче функции больше не относятся к вызвавшему скрипту.
        *binding = Some(usize::MAX);
        let anchor = (planet != 0).then_some(planet);
        // П. 2: звёзды и планеты.
        let Some(picked) = self.scr_pick_stars(&f.stars, f.constellations, star, anchor) else {
            self.script_log
                .push(format!("ScriptRun {name}: звёзды не подобрались"));
            return false;
        };
        let mut vars: Vec<(String, Value)> = Vec::new();
        let mut recs = Vec::new();
        for (k, st) in f.stars.iter().enumerate() {
            let z = picked.stars[k];
            vars.push((st.name.clone(), Value::Dword(REF_STAR | z)));
            let planets: Vec<(String, PlanetId)> = st
                .planets
                .iter()
                .zip(&picked.planets[k])
                .map(|(sp, &p)| (sp.name.clone(), p))
                .collect();
            for (n, p) in &planets {
                vars.push((n.clone(), Value::Dword(REF_PLANET | p)));
            }
            recs.push(ScriptStarRec {
                name: st.name.clone(),
                star: z,
                planets,
                tail: 0,
            });
        }
        // Пп. 3–4: точки и предметы — ссылки на свои записи (номер в списке скрипта).
        for (k, n) in f.places.iter().enumerate() {
            vars.push((
                n.clone(),
                Value::Dword(super::tutorial::REF_PLACE | k as u32),
            ));
        }
        for (k, n) in f.items.iter().enumerate() {
            vars.push((
                n.clone(),
                Value::Dword(super::tutorial::REF_SITEM | k as u32),
            ));
        }
        let planet_of = |n: &str| {
            recs.iter()
                .flat_map(|r| r.planets.iter())
                .find(|(x, _)| x == n)
                .map(|(_, p)| *p)
        };
        let Some(mut ships) = self.scr_group_ships(&f.groups, &planet_of) else {
            self.script_log
                .push(format!("ScriptRun {name}: корабли групп не набрались"));
            return false;
        };
        // П. 6: баланс сил групп и добор.
        if !self.scr_balance_groups(&f.groups, &f.relation_defs, &planet_of, &mut ships) {
            self.script_log
                .push(format!("ScriptRun {name}: баланс групп вне границ"));
            return false;
        }
        // П. 8: локальные переменные со ссылками и 7 служебными — до начального кода.
        for v in &mut init_vars {
            if let Some((_, x)) = vars.iter().find(|(n, _)| *n == v.name) {
                v.value = x.clone();
            }
        }
        for (n, kind) in SERVICE_VARS {
            if !init_vars.iter().any(|v| v.name == n) {
                init_vars.push(Var {
                    name: n.into(),
                    value: if kind == 2 {
                        Value::Dword(0)
                    } else {
                        Value::Int(0)
                    },
                });
            }
        }
        let player = script_player(self);
        for s in &ships {
            // Игрок держит по привязке на каждый скрипт; прочие корабли выходят из прежних скриптов.
            if Some(s.ship) != player {
                self.ai.script_ships.retain(|x| x.ship != s.ship);
                for r in &mut self.ai.scripts.scripts {
                    r.ships.retain(|x| x.ship != s.ship);
                }
            }
            self.ai.script_ships.push(crate::aidata::ScriptShip {
                script: file.clone(),
                group: s.group,
                ship: s.ship,
                state: s.state,
            });
        }
        let index = replace.unwrap_or(self.ai.scripts.scripts.len());
        let rec = mv_script::state::ScriptRec {
            file: file.clone(),
            launch_class,
            init_vars,
            stars: recs,
            items: f
                .items
                .iter()
                .map(|n| ScriptItemRec {
                    name: n.clone(),
                    ..Default::default()
                })
                .collect(),
            ships: ships.clone(),
            owner,
            ..Default::default()
        };
        if replace.is_some() {
            let old = std::mem::replace(&mut self.ai.scripts.scripts[index], rec);
            self.close_script_messages(&old);
        } else {
            self.ai.scripts.scripts.push(rec);
        }
        // Номер активного — до начального кода (`IsScriptActive` своего шаблона уже 1), у перезапуска прежний; число и
        // день — после всего запуска ([`World::script_run_inner`]).
        let templates = &mut self.ai.scripts.templates;
        match templates.iter_mut().find(|t| t.name == name) {
            _ if owner != 0 => {}
            Some(t) if replace.is_none() => t.active = index as i32,
            Some(_) => {}
            None => templates.push(Template {
                name: name.to_string(),
                runs: 0,
                last_day: 0,
                active: index as i32,
            }),
        }
        // П. 7: отношения групп.
        self.launch_relations(index, &f.relation_defs);
        self.run_block(index, &c.init, 0, None);
        // П. 11: предметы.
        self.launch_items(index, &f.item_defs);
        // П. 12: начальные состояния — с конца списка привязок: код входа, затем код дня состояния.
        // Код входа видит ещё предыдущий корабль обхода, у первого — 0.
        let mut cur = 0;
        for s in ships.iter().rev() {
            let Ok(i) = usize::try_from(s.state) else {
                continue;
            };
            if let Some(enter) = c.enter.get(i) {
                self.run_block(index, enter, cur, None);
            }
            cur = s.ship;
            if i < f.states.len()
                && self
                    .ships
                    .get(&s.ship)
                    .is_some_and(|ship| !ship.human && ship.player.is_none())
            {
                self.apply_state_order(s.ship);
                self.state_guns(s.ship);
                self.check_script_state(index, s.ship);
            }
            if let Some(day) = c.day.get(i) {
                self.run_block(index, day, s.ship, None);
            }
        }
        // П. 13: звёзды с признаком «защищать».
        let guarded: Vec<StarId> = (f.stars.iter().zip(&picked.stars))
            .filter(|(st, _)| st.protect)
            .map(|(_, &z)| z)
            .collect();
        for z in guarded {
            self.launch_protect(z);
        }
        *binding = Some(index);
        true
    }

    /// Запуск скрипта, который защищает звезду `z`: у доминаторов и военных
    /// пиратов (положение 8) прочих звёзд в обычном космосе снимается приказ прыжка в `z`; у базы `CB`, летящей к `z`, —
    /// звезда и день перелёта и любой приказ. Замок приказов скрипта не снимается, ушедшие в гипер долетают.
    fn launch_protect(&mut self, z: StarId) {
        use crate::ai::view::LABEL_DOMINATOR;
        let ids: Vec<ShipId> = (self.ships.values())
            .filter(|s| s.star != z && !self.is_player_ship(s))
            .filter(|s| !s.hyper && s.planet.is_none() && s.docked.is_none())
            .map(|s| s.id)
            .collect();
        for id in ids {
            let s = &self.ships[&id];
            let raid = s.order.kind == OrderKind::Jump
                && s.order.obj == z
                && (s.look.label == LABEL_DOMINATOR || s.ai.standing == 8);
            let base = s.ai.station_fly_to.0 == z && self.station_kind(id) == "CB";
            if base && let Some(s) = self.ships.get_mut(&id) {
                s.ai.station_fly_to = (0, 0);
            }
            if (raid || base)
                && self.give_order(id, Order::none())
                && let Some(s) = self.ships.get_mut(&id)
            {
                s.ai.absolute = false;
            }
        }
    }
}

impl Host<'_> {
    /// `ScriptRun` запускает сразу, `GRun()` — флаг глобального запуска.
    /// `ShipOut([корабль])` — привязка корабля к скрипту снимается; скрипт без привязок снимается после своего кода
    /// суток (`World::scripts_turn`),
    /// `Blazer()`, `Keller()`, `Terron()` — корабль босса или 0.
    pub(super) fn launch_api(&mut self, name: &str, a: &[Value]) -> Option<Value> {
        Some(match name {
            "Blazer" | "Keller" | "Terron" => {
                let i = ["Blazer", "Keller", "Terron"]
                    .iter()
                    .position(|n| *n == name)
                    .unwrap_or(0);
                let id = self.w.ai.bosses[i];
                if id != 0 && self.w.ships.contains_key(&id) {
                    ship_ref(id)
                } else {
                    Value::Dword(0)
                }
            }
            "GRun" => {
                self.grun = true;
                Value::Empty
            }
            "StarCustomFaction" => {
                // Имя своей фракции звезды; с именем — записать, пустое — скриптовый пересчёт стороны.
                let Some(z) = a.first().and_then(|v| Self::obj(v, REF_STAR)) else {
                    return Some(Value::Str(String::new()));
                };
                let old = self
                    .w
                    .stars
                    .get(&z)
                    .map(|s| s.ai.faction_name.clone())
                    .unwrap_or_default();
                if let Some(Value::Str(name)) = a.get(1) {
                    if let Some(st) = self.w.stars.get_mut(&z) {
                        st.ai.faction = !name.is_empty();
                        st.ai.faction_name = name.clone();
                    }
                    if name.is_empty() {
                        self.w.script_side(z);
                    }
                }
                Value::Str(old)
            }
            "ShipOut" => {
                // Игрок выходит из текущего скрипта, прочий корабль — из того, где он есть.
                // Привязка корабля к этому скрипту снимается (у игрока — все его привязки здесь); без аргумента —
                // текущий корабль; скрипт сразу не кончается.
                let id = match a.first() {
                    Some(v) => Self::obj(v, REF_SHIP),
                    None => (self.cur != 0).then_some(self.cur),
                };
                if let Some(id) = id {
                    let player = (self.w.ships.get(&id)).is_some_and(|s| self.w.is_player_ship(s));
                    if player {
                        let file = self.rec().map(|r| r.file.clone());
                        if let Some(rec) = self.w.ai.scripts.scripts.get_mut(self.script) {
                            rec.ships.retain(|s| s.ship != id);
                        }
                        self.w
                            .ai
                            .script_ships
                            .retain(|s| !(s.ship == id && Some(&s.script) == file.as_ref()));
                    } else {
                        for rec in &mut self.w.ai.scripts.scripts {
                            rec.ships.retain(|s| s.ship != id);
                        }
                        self.w.ai.script_ships.retain(|s| s.ship != id);
                    }
                }
                Value::Empty
            }
            "ScriptRun" => {
                let star = a.first().and_then(|v| Self::obj(v, REF_STAR)).unwrap_or(0);
                let planet = a.get(1).and_then(|v| Self::obj(v, REF_PLANET)).unwrap_or(0);
                let n = match a.get(2) {
                    Some(Value::Str(s)) => s.clone(),
                    _ => return Some(Value::Int(0)),
                };
                let ran = match self.w.run_owner(self.script, &n) {
                    0 => self.w.script_run_inner(star, planet, &n, false, true),
                    owner => self.w.script_run_for(star, planet, &n, owner, true),
                };
                Value::Int(i32::from(ran))
            }
            _ => return None,
        })
    }
}
