use crate::forms::{Form, Kind, build, res::Res};
use std::collections::BTreeMap;

pub const RACES: [&str; 5] = ["Maloc", "Peleng", "People", "Fei", "Gaal"];
pub(crate) const NAME_MAX: usize = 13;
/// Виды предметов выбора 1…7; 8…12 — оружие `W01…W05`.
const ITEMS: [&str; 7] = [
    "FuelTanks",
    "Engine",
    "Radar",
    "Scaner",
    "RepairRobot",
    "CargoHook",
    "DefGenerator",
];
/// Выдвижная панель сложности: задвинута и выдвинута, шаг — 10 точек за 10 мс.
const PANEL_UP: i32 = -449;
const SLIDE_MS: u64 = 10;
const YELLOW: &str = "255,240,100";
/// Наибольший уровень составляющей сложности.
const LEVEL_MAX: u8 = 9;
/// Второе нажатие по той же кнопке не позже — двойной щелчок (как в списках меню).
const DOUBLE_MS: u128 = 500;

/// Первый уровень окна группы при уровне `l`.
fn first_of(l: u8) -> u8 {
    l.saturating_sub(3)
}

/// Нажатие кнопки `k` (1…4) группы с окном от `first`: уровень — подпись кнопки; с `Ctrl+Shift` крайние кнопки
/// сперва двигают окно на 1 (4-я — вверх, 1-я — вниз, в пределах 0…9). Итог — окно и уровень.
fn group_press(first: u8, k: u8, ctrl_shift: bool) -> (u8, u8) {
    let first = match k {
        4 if ctrl_shift => (first + 1).min(LEVEL_MAX - 3),
        1 if ctrl_shift => first.saturating_sub(1),
        _ => first,
    };
    (first, first + k - 1)
}

/// Цвет процента сложности.
pub fn percent_color(p: u32) -> [u8; 3] {
    match p {
        0..=50 => [0, 255, 0],
        51..=100 => [254, 255, 255],
        101..=150 => [255, 240, 100],
        151..=200 => [255, 166, 0],
        _ => [255, (166 - (166 * (p.min(500) - 200) / 300)) as u8, 0],
    }
}

/// Процент сложности: `(Σ (50 + 50·Lᵢ)) div 8`.
pub fn percent(levels: &[u8; 8]) -> u32 {
    levels.iter().map(|&l| 50 + 50 * u32::from(l)).sum::<u32>() / 8
}

/// Значок предмета выбора `c`.
pub fn item_icon(c: u8) -> String {
    match c {
        1..=7 => format!("GI,Bm.Items.2{}1s", ITEMS[usize::from(c - 1)]),
        _ => format!("GI,Bm.Items.2W0{}s", c.saturating_sub(7).clamp(1, 5)),
    }
}

/// Имя допустимо: без пробелов по краям непустое; знаков меток нет — сервер такое имя не примет.
pub fn name_ok(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.contains(['<', '>', '{', '}'])
        && name.chars().count() <= NAME_MAX
}

fn ranger_name(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !"<>{}".contains(*c))
        .take(NAME_MAX)
        .collect()
}

fn visible_name(name: &str, font: Option<&mv_media::aft::Font>) -> bool {
    name_ok(name) && font.is_some_and(|font| name.trim().chars().all(|c| font.glyph(c).is_some()))
}

fn portrait_step(face: usize, count: usize, name: &str) -> usize {
    let n = count.max(1);
    match name {
        "FaceLeft" => (face + n - 1) % n,
        "FaceRight" => (face + 1) % n,
        _ => face,
    }
}

/// Число портретов рас: ключи `00`, `01`, … подряд в `Data.StyleFace<раса>`.
pub fn face_counts(res: &Res) -> [usize; 5] {
    RACES.map(|r| {
        res.cfg
            .main
            .block(&format!("Data.StyleFace{r}"))
            .map_or(0, |b| {
                (0..)
                    .take_while(|i| b.get(&format!("{i:02}")).is_some())
                    .count()
            })
    })
}

/// Что сделать владельцу.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Close,
    /// «ОК»: выбор записан, нужна новая игра.
    Start,
}

/// Экран новой игры поверх формы `ML.GameSettings`.
pub struct NewGame {
    pub race: usize,
    pub face: usize,
    faces: [usize; 5],
    pub chr: u8,
    /// Две группы кнопок мода EvoNewBeginnings. Значения из Lang,
    /// базовый характер выбирается только при подтверждении.
    backgrounds: Option<[u8; 10]>,
    alternate: bool,
    pub name: String,
    name_edited: bool,
    name_font: Option<std::sync::Arc<mv_media::aft::Font>>,
    /// Каретки имени и адреса (номер знака) и фокус поля имени.
    name_pos: usize,
    addr_pos: usize,
    name_focus: bool,
    pub skills: [u8; 2],
    skill_slot: usize,
    pub items: [u8; 2],
    item_slot: usize,
    pub levels: [u8; 8],
    /// Окно уровней каждой группы — первый показанный уровень: двигается не от всякого щелчка.
    first: [u8; 8],
    /// Зажаты `Ctrl` и `Shift`; ставит владелец перед нажатием и клавишей.
    pub ctrl_shift: bool,
    /// Зажат `Ctrl` — `Ctrl+V` полей; ставит владелец так же.
    pub ctrl: bool,
    /// Прошлое нажатие по готовому уровню — для двойного щелчка.
    preset_click: Option<(u8, std::time::Instant)>,
    pub iron: bool,
    custom: bool,
    panel_y: i32,
    open: bool,
    last_tick: Option<u64>,
    rng: u64,
    names: BTreeMap<usize, Vec<String>>,
    /// Показанная подсказка.
    shown_help: String,
    /// Описание характера (без лобби) и то, что сейчас в `Info`.
    base_info: String,
    shown_info: String,
    /// Тонкая настройка: панель и значения блока `CustomRules`.
    pub rules: super::rules::Rules,
    /// Режим «Войти»: адрес хоста; сложности, тонкой настройки и
    /// «железной воли» нет — их выбирает хост. `None` — новая игра.
    pub join: Option<String>,
    /// Ввод идёт в адрес (`Tab` переключает имя и адрес).
    addr_focus: bool,
    /// Лобби входа (протокол 95): подключение экрана «Войти» к хосту — адрес, имя и связь; ждущая смена адреса или имени
    /// (с какого мс); строка партии для подсказки.
    probe: Option<(String, String, crate::net::Net)>,
    probe_want: Option<((String, String), u64)>,
    /// При явном отказе хоста не повторяем запрос до смены полей.
    probe_refused: Option<(String, String)>,
    lobby: String,
}

/// Цвет строки лобби в панели описания.
const LOBBY: &str = "120,200,255";

/// Адрес хоста по умолчанию: свой порт движка на этой машине.
pub const JOIN_DEFAULT: &str = "127.0.0.1:27215";

/// Строка лобби экрана «Войти» (протокол 95): ход партии, игроки в сети (готов — с пометкой), прочие, входящие (кроме
/// себя), свободные рейнджеры сохранения (протокол 104); имя `me` есть в партии — «войдёте в своего рейнджера». Адреса
/// нет: он в строке «Хост» рядом с именем.
fn lobby_line(
    day: u32,
    players: &[mv_proto::PlayerInfo],
    joining: &[String],
    free: &[String],
    me: &str,
) -> String {
    let on: Vec<String> = players
        .iter()
        .filter(|p| p.online)
        .map(|p| {
            if p.ready {
                format!("{} (готов)", p.name)
            } else {
                p.name.clone()
            }
        })
        .collect();
    let off: Vec<&str> = players
        .iter()
        .filter(|p| !p.online)
        .map(|p| p.name.as_str())
        .collect();
    let me = me.trim();
    let mut s = format!("Ход {day}");
    if !on.is_empty() {
        s.push_str(&format!(". В игре: {}", on.join(", ")));
    }
    if !off.is_empty() {
        s.push_str(&format!(". Не в сети: {}", off.join(", ")));
    }
    let others: Vec<&str> = joining
        .iter()
        .filter(|n| n.as_str() != me)
        .map(String::as_str)
        .collect();
    if !others.is_empty() {
        s.push_str(&format!(". Входят: {}", others.join(", ")));
    }
    if !free.is_empty() {
        s.push_str(&format!(". Свободные рейнджеры: {}", free.join(", ")));
    }
    s.push('.');
    let known = players
        .iter()
        .find(|p| p.name == me)
        .map(|p| (p.name.clone(), p.online))
        .or_else(|| {
            let low = me.to_lowercase();
            free.iter()
                .find(|n| n.as_str() == me)
                .or_else(|| free.iter().find(|n| n.to_lowercase() == low))
                .map(|n| (n.clone(), false))
        });
    match known {
        Some((n, true)) => s.push_str(&format!(" «{n}» уже в игре — выберите другое имя.")),
        Some((n, false)) => s.push_str(&format!(
            " «{n}» есть в партии — войдёте в своего рейнджера."
        )),
        None => s.push_str(" Имени нет в партии — войдёте новым рейнджером."),
    }
    s
}

/// Адрес хоста и имя из `mv_join.txt` (вторая строка — с версии с именем; пустая или длинная — не берётся).
fn join_parse(s: &str) -> (String, Option<String>) {
    let mut it = s.lines().map(str::trim);
    let addr = it
        .next()
        .filter(|a| !a.is_empty())
        .unwrap_or(JOIN_DEFAULT)
        .to_string();
    let name = it.next().filter(|n| name_ok(n)).map(str::to_string);
    (addr, name)
}

/// Адрес и имя последнего входа (`mv_join.txt` профиля; нет — адрес по умолчанию).
pub fn saved_join() -> (String, Option<String>) {
    let saved = join_file()
        .filter(|_| !cfg!(test))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    join_parse(&saved)
}

/// Запомнить адрес и имя входа (`mv_join.txt`); тесты профиль пользователя не трогают.
pub fn save_join(addr: &str, name: &str) {
    if let Some(p) = join_file().filter(|_| !cfg!(test)) {
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(p, format!("{}\n{}", addr.trim(), name.trim()));
    }
}

fn join_file() -> Option<std::path::PathBuf> {
    super::main_menu::profile_dir().map(|p| p.join("mv_join.txt"))
}

impl NewGame {
    /// Правила партии для генератора и мира: при включённой тонкой настройке — 44 байта ([`super::rules::Rules`]),
    /// иначе пусто.
    pub fn party_rules(&self) -> Vec<u8> {
        if self.custom {
            self.rules.party_bytes(&self.levels)
        } else {
            Vec::new()
        }
    }

    /// Чит-код `SEED`: нажата «Тонкая настройка» — свои правила партии; у входящего
    /// галактика хоста.
    pub fn seed_asked(&self) -> bool {
        self.custom && self.join.is_none()
    }
}

fn file_path() -> Option<std::path::PathBuf> {
    super::main_menu::profile_dir().map(|p| p.join("newgame.txt"))
}

impl NewGame {
    pub fn open(form: &mut Form, res: &mut Res, seed: u64) -> Self {
        let text = file_path()
            .and_then(|p| std::fs::read(p).ok())
            .map(|d| d.iter().map(|&b| encoding_cp1251(b)).collect::<String>())
            .unwrap_or_default();
        Self::from_text(form, res, seed, &text)
    }

    fn from_text(form: &mut Form, res: &mut Res, seed: u64, text: &str) -> Self {
        let faces = face_counts(res);
        let names = (0..5)
            .map(|r| {
                let list = res
                    .cfg
                    .lang
                    .block(&format!("ShipName.Ranger.{}", RACES[r]))
                    .map(|b| {
                        b.items
                            .iter()
                            .filter_map(|it| it.value.as_param().map(|v| v.trim().to_string()))
                            .filter(|v| !v.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                (r, list)
            })
            .collect();
        // Файл: «ключ=значение» построчно, блок `CustomRules ^{ … }` — как есть.
        let file: Vec<(String, String)> = text
            .lines()
            .filter(|l| !l.starts_with('\t') && !l.trim().is_empty() && l.trim() != "}")
            .filter_map(|l| {
                l.split_once('=')
                    .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            })
            .collect();
        // Строки блока `CustomRules` — с табуляцией.
        let block: Vec<(String, String)> = text
            .lines()
            .filter(|l| l.starts_with('\t'))
            .filter_map(|l| {
                l.split_once('=')
                    .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            })
            .collect();
        let rules = super::rules::Rules::open(res, &block);
        let get = |k: &str| file.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.as_str());
        let num = |k: &str| get(k).and_then(|v| v.parse::<i64>().ok());
        let race = RACES
            .iter()
            .position(|r| Some(*r) == get("Race"))
            .unwrap_or(2);
        let chr = num("Char").filter(|c| (1..=5).contains(c)).unwrap_or(3) as u8;
        let face = num("Face").filter(|&f| f >= 0).unwrap_or(0) as usize;
        let s = (num("Skill1"), num("Skill2"));
        let skills = match s {
            (Some(a), Some(b)) if (0..=5).contains(&a) && (0..=5).contains(&b) && a != b => {
                [a as u8, b as u8]
            }
            _ => [0, 3],
        };
        let i = (num("Item1"), num("Item2"));
        let items = match i {
            (Some(a), Some(b)) if (1..=12).contains(&a) && (1..=12).contains(&b) && a != b => {
                [a as u8, b as u8]
            }
            _ => [1, 2],
        };
        let mut levels = [0u8; 8];
        for (k, l) in levels.iter_mut().enumerate() {
            *l = num(&format!("Level{k}"))
                .filter(|v| (0..=9).contains(v))
                .unwrap_or(0) as u8;
        }
        let name = get("Name").map(str::to_string).filter(|n| name_ok(n));
        let mut g = Self {
            race,
            face: face.min(faces[race].saturating_sub(1)),
            faces,
            chr,
            backgrounds: form
                .find("CharSwitch")
                .is_some()
                .then(|| {
                    std::array::from_fn(|i| {
                        let group = if i < 5 { "Char" } else { "AltChar" };
                        let key = format!("FormGameSet2.Common.Class{group}{}", i % 5 + 1);
                        mv_core::background::code(&build::lang(&res.cfg, &key).unwrap_or_default())
                    })
                })
                .filter(|b| !b.contains(&0)),
            alternate: false,
            name: name.clone().unwrap_or_default(),
            name_edited: name.is_some(),
            name_font: res.font(
                form.find("PlayerName")
                    .and_then(|id| form.nodes[id].param("Font"))
                    .unwrap_or("Font.2Normal"),
            ),
            name_pos: name.as_deref().map_or(0, |n| n.chars().count()),
            addr_pos: 0,
            name_focus: false,
            skills,
            skill_slot: 0,
            items,
            item_slot: 0,
            levels,
            first: levels.map(first_of),
            ctrl_shift: false,
            ctrl: false,
            preset_click: None,
            iron: get("IronWill").is_some_and(|v| v.eq_ignore_ascii_case("true")),
            custom: build::yes(get("UseCustomRules")),
            panel_y: PANEL_UP,
            open: false,
            last_tick: None,
            rng: seed | 1,
            names,
            shown_help: String::new(),
            base_info: String::new(),
            shown_info: String::new(),
            rules,
            join: None,
            addr_focus: false,
            probe: None,
            probe_want: None,
            probe_refused: None,
            lobby: String::new(),
        };
        if !g.name_edited {
            g.random_name();
        }
        g.prepare(form);
        g.fill(form, res);
        g
    }

    /// Режим «Войти»: панели сложности и тонкой настройки и «железная воля» скрыты, вместо неё — адрес хоста (последний
    /// введённый, `mv_join.txt` профиля). `Tab` — ввод в адрес или в имя.
    pub fn join_mode(&mut self, form: &mut Form, res: &Res) {
        // `mv_join.txt`: адрес, второй строкой — имя последнего входа (вход в загруженную партию тем же именем —
        // свой прежний рейнджер).
        let saved = join_file()
            .filter(|_| !cfg!(test))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        let (addr, name) = join_parse(&saved);
        if let Some(n) = name {
            self.name = n;
        }
        self.name_pos = self.name.chars().count();
        self.addr_pos = addr.chars().count();
        self.join = Some(addr);
        self.addr_focus = false;
        for n in ["PanelLevels", "PanelExtended", "MvIronWill"] {
            form.set_active(n, false);
        }
        if let Some(id) = form.find("MvIronWillText") {
            let n = &mut form.nodes[id];
            n.pos.0 = 302;
            n.size.0 = 179;
        }
        self.fill(form, res);
    }

    /// Адрес и имя из окна «Присоединиться» (рейнджера с этим именем у хоста нет — создание нового); пустое имя —
    /// случайное: своё в партии уже занято.
    pub fn join_prefill(&mut self, form: &mut Form, res: &Res, addr: &str, name: &str) {
        self.join = Some(addr.to_string());
        self.addr_pos = addr.chars().count();
        if name.is_empty() {
            self.random_name();
        } else {
            self.name = ranger_name(name);
        }
        self.name_pos = self.name.chars().count();
        self.addr_focus = false;
        self.fill(form, res);
    }

    fn valid_name(&self) -> bool {
        visible_name(&self.name, self.name_font.as_deref())
    }

    fn rand(&mut self, n: usize) -> usize {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x % n.max(1) as u64) as usize
    }

    /// Случайное имя расы: строки длиннее 13 перетягиваются.
    fn random_name(&mut self) {
        let list = self.names.get(&self.race).cloned().unwrap_or_default();
        let short: Vec<&String> = list
            .iter()
            .filter(|n| n.chars().count() <= NAME_MAX)
            .collect();
        if !short.is_empty() {
            self.name = short[self.rand(short.len())].clone();
            self.name_pos = self.name.chars().count();
        }
    }

    /// Один раз: поле имени — надписью (своего поля ввода у слоя форм нет), «железная воля» — картинка и надпись.
    fn prepare(&mut self, form: &mut Form) {
        if let Some(id) = form.find("PlayerName") {
            let n = &mut form.nodes[id];
            n.kind = Kind::Label;
            for (k, v) in [
                ("AlignX", "Center"),
                ("AlignY", "CenterEx"),
                ("WordWrap", "False"),
            ] {
                n.p.insert(k.into(), v.into());
            }
        }
        if let Some(pc) = form.find("PanelChar") {
            let sw = form.add_child(
                pc,
                Kind::Button,
                crate::forms::Rect::new(302, 518, 17, 17),
                1.0,
            );
            let n = &mut form.nodes[sw];
            n.name = "MvIronWill".into();
            n.p.insert("Help".into(), "FormGameSet2.Common.HelpIronWill".into());
            // Место надписи — по снимку рядом с игрой (1280×720).
            let lb = form.add_child(
                pc,
                Kind::Label,
                crate::forms::Rect::new(321, 514, 150, 21),
                1.0,
            );
            let n = &mut form.nodes[lb];
            n.name = "MvIronWillText".into();
            for (k, v) in [
                ("Font", "Font.2Ranger"),
                ("AlignX", "Left"),
                ("AlignY", "CenterEx"),
                ("WordWrap", "False"),
            ] {
                n.p.insert(k.into(), v.into());
            }
        }
        // Закрытая выдвижная панель: кнопки групп скрыты.
        self.show_groups(form);
    }

    fn show_groups(&self, form: &mut Form) {
        let open = self.panel_y == 0;
        for g in 0..8 {
            for k in 1..=4 {
                form.set_active(&format!("Level{k}_{g}"), open);
                form.set_active(&format!("NameGroup{}Level{}", g + 1, k - 1), open);
            }
        }
        form.set_active("LevelOpen", !self.open);
        form.set_active("LevelClose", self.open);
    }

    pub fn choice(&self) -> (u8, u8) {
        let Some(keys) = &self.backgrounds else {
            return (self.chr, 0);
        };
        let slot = usize::from(self.chr.clamp(1, 5) - 1) + if self.alternate { 5 } else { 0 };
        let code = keys[slot];
        (
            mv_core::background::story(code).map_or(self.chr, |s| s.1),
            code,
        )
    }

    /// Всё на форме — по состоянию.
    pub fn fill(&mut self, form: &mut Form, res: &Res) {
        let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
        let race = RACES[self.race];
        for (r, name) in RACES.iter().enumerate() {
            down(form, &format!("Race{name}"), r == self.race);
        }
        let has_face = self.faces[self.race] > 0;
        form.set_active("CaptainI", has_face);
        form.set_active("CaptainA", has_face);
        if has_face {
            form.set_image("CaptainI", &format!("Bm.Captain.2{race}{}i", self.face));
            super::pilot::captain_anim(
                form,
                "CaptainA",
                &format!("Bm.Captain.2{race}{}i", self.face),
            );
        }
        let group = if self.alternate { "AltChar" } else { "Char" };
        if self.backgrounds.is_some() {
            let bg = if self.alternate { "AltCharBG" } else { "2Left" };
            form.set_image("CharBG", &format!("Bm.FormGameSet2.{bg}"));
            for c in 1..=5 {
                for g in ["Char", "AltChar"] {
                    form.set_active(&format!("{g}{c}"), g == group);
                    form.set_active(&format!("Label{g}{c}"), g == group);
                }
                down(
                    form,
                    &format!("AltChar{c}"),
                    self.alternate && c == self.chr,
                );
            }
        }
        for c in 1..=5 {
            down(form, &format!("Char{c}"), !self.alternate && c == self.chr);
        }
        form.set_text("PlayerName", &self.name);
        let info = lang(&format!("FormGameSet2.{race}.{group}{}", self.chr)).replace(
            "<Name>",
            &format!("<color={YELLOW}>{}</color>", self.name.trim()),
        );
        self.base_info = info;
        self.show_info(form);
        for s in 0..6u8 {
            down(form, &format!("Skill{}", s + 1), self.skills.contains(&s));
        }
        let s = i32::from(self.skills[self.skill_slot]);
        if let Some(id) = form.find("SkillCur") {
            form.nodes[id].pos = (68 + 55 * s, 109);
        }
        for c in 1..=12u8 {
            down(form, &format!("Item{c}"), self.items.contains(&c));
            if let Some(id) = form.find(&format!("ItemI{c}")) {
                form.nodes[id].p.insert("Image".into(), item_icon(c));
            }
        }
        let c = i32::from(self.items[self.item_slot]) - 1;
        if let Some(id) = form.find("ItemCur") {
            form.nodes[id].pos = (68 + 55 * (c % 6), 210 + 61 * (c / 6));
        }
        // Сложность.
        let all = self.levels[0];
        let same = self.levels.iter().all(|&l| l == all);
        for k in 1..=4u8 {
            down(form, &format!("Level{k}"), same && all == k - 1);
        }
        down(form, "LevelUser", !same);
        let p = percent(&self.levels);
        form.set_text("LevelProc", &format!("{p}%"));
        form.set_text_color("LevelProc", percent_color(p));
        for g in 0..8usize {
            let lv = self.levels[g];
            let f = self.first[g];
            for k in 1..=4u8 {
                let v = f + k - 1;
                down(form, &format!("Level{k}_{g}"), v == lv);
                let (text, color) = group_label(&lang, g + 1, v);
                let name = format!("NameGroup{}Level{}", g + 1, k - 1);
                form.set_text(&name, &text);
                form.set_text_color(&name, color);
                // Подсказка — тоже по уровню кнопки в окне группы.
                if let Some(id) = form.find(&format!("Level{k}_{g}")) {
                    form.nodes[id].p.insert("Help".into(), group_help(g + 1, v));
                }
            }
        }
        down(form, "ButExtended", self.custom);
        // «Железная воля».
        if let Some(id) = form.find("MvIronWill") {
            let st = if self.iron { "D" } else { "N" };
            let n = &mut form.nodes[id];
            for (k, v) in [
                ("ImageNormal", format!("GI,Bm.FormOptions2.2Switch{st}")),
                ("ImageNormalA", "GI,Bm.FormOptions2.2SwitchA".to_string()),
            ] {
                n.p.insert(k.into(), v);
            }
        }
        if let Some(a) = &self.join {
            // Адрес хоста: под вводом — жёлтый и с кареткой, иначе зелёный.
            form.set_text("MvIronWillText", &format!("{ADDR_LABEL}{a}"));
            form.set_text_color(
                "MvIronWillText",
                if self.addr_focus {
                    [255, 239, 132]
                } else {
                    [0, 200, 0]
                },
            );
        } else {
            form.set_text("MvIronWillText", &lang("FormGameSet2.Common.IronWill"));
            form.set_text_color(
                "MvIronWillText",
                if self.iron { [255, 0, 0] } else { [0, 200, 0] },
            );
        }
        let addr_ok = self.join.as_ref().is_none_or(|a| !a.trim().is_empty());
        form.set_disabled("Ok", !self.valid_name() || !addr_ok);
        self.marks(form);
        self.help(form, res);
        form.relayout();
    }

    /// Каретки полей: имя — по центру поля, адрес — за подписью «Хост: ».
    fn marks(&mut self, form: &mut Form) {
        self.name_pos = self.name_pos.min(self.name.chars().count());
        if let Some(id) = form.find("PlayerName") {
            let caret = (self.name_focus && !self.addr_focus).then_some(self.name_pos);
            crate::forms::edit::mark(form, id, caret, false);
        }
        if let Some(a) = &self.join
            && let Some(id) = form.find("MvIronWillText")
        {
            self.addr_pos = self.addr_pos.min(a.chars().count());
            let caret = self
                .addr_focus
                .then_some(ADDR_LABEL.chars().count() + self.addr_pos);
            crate::forms::edit::mark(form, id, caret, false);
        }
    }

    /// Строка подсказки: то, что под мышью; при неверном имени — `ErrorName`.
    /// Мышь над панелью тонкой настройки (если открыта).
    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        if self.rules.shown {
            self.rules.mouse_move(form, x, y);
        }
    }

    /// Нажатие мыши: тонкая настройка; щелчок в окне — фокус полю имени, по адресу хоста — адресу.
    pub fn mouse_down(&mut self, form: &mut Form) {
        if self.rules.shown {
            self.rules.mouse_down(form);
            return;
        }
        self.name_focus = true;
        if self.join.is_some() {
            let (x, y) = form.mouse;
            self.addr_focus = form
                .find("MvIronWillText")
                .is_some_and(|id| form.nodes[id].clip.has(x, y));
        }
        self.marks(form);
    }

    pub fn mouse_up(&mut self, form: &mut Form) {
        if self.rules.shown {
            self.rules.mouse_up(form);
        }
    }

    pub fn wheel(&mut self, form: &mut Form, lines: i32) {
        if self.rules.shown {
            self.rules.wheel(form, lines);
        }
    }

    /// Панель `Info`: описание характера, а на экране «Войти» под ним — партия хоста (лобби, протокол 95). Строка
    /// подсказки `LabelHelp` в три строки её не вмещала.
    fn show_info(&mut self, form: &mut Form) {
        let text = if self.join.is_some() && !self.lobby.is_empty() {
            format!("{}\n<color={LOBBY}>{}</color>", self.base_info, self.lobby)
        } else {
            self.base_info.clone()
        };
        if text != self.shown_info {
            form.set_text("Info", &text);
            self.shown_info = text;
        }
    }

    pub fn help(&mut self, form: &mut Form, res: &Res) {
        let text = if self.valid_name() {
            match form.help_key().as_deref().and_then(|k| k.strip_suffix('+')) {
                Some(k) => build::lang(&res.cfg, k).map(|t| format!("{t}+")),
                None => form.help_text(&res.cfg),
            }
            .unwrap_or_default()
        } else {
            build::lang(&res.cfg, "FormGameSet2.Common.ErrorName").unwrap_or_default()
        };
        self.show_info(form);
        if text != self.shown_help {
            form.set_text("LabelHelp", &text);
            self.shown_help = text;
        }
    }

    /// Лобби входа (протокол 95): пока открыт экран «Войти» с верными адресом и именем, держать подключение
    /// [`crate::net::start_probe`] к хосту — у хоста «Входят: имя», ход ждёт; смена адреса или имени — новое подключение
    /// через 0,7 с покоя. Сообщения партии — в строку подсказки.
    fn probe_tick(&mut self, now: u64) {
        if !cfg!(test) {
            self.probe_with(now, crate::net::start_probe);
        }
    }

    fn probe_with(&mut self, now: u64, start: impl FnOnce(String, String) -> crate::net::Net) {
        use std::sync::mpsc::TryRecvError;

        let Some(addr) = self.join.as_ref().map(|a| a.trim().to_string()) else {
            return;
        };
        let name = self.name.trim().to_string();
        let key = (addr, name);
        if self.probe_refused.as_ref() == Some(&key) {
            return;
        }
        self.probe_refused = None;
        let current = self
            .probe
            .as_ref()
            .is_some_and(|(a, n, _)| (a, n) == (&key.0, &key.1));
        if !current {
            self.probe = None;
            if key.0.is_empty() || !self.valid_name() {
                self.probe_want = None;
                self.lobby.clear();
                return;
            }
            match &self.probe_want {
                Some((k, t)) if *k == key => {
                    if now.saturating_sub(*t) >= 700 {
                        self.probe_want = None;
                        self.lobby = format!(
                            "Связь с хостом {}… Адрес хоста — строка «{}» слева: щёлкните её и впишите IP:27215 \
                             (Tab — имя или адрес).",
                            key.0,
                            ADDR_LABEL.trim_end_matches([':', ' '])
                        );
                        let net = start(key.0.clone(), key.1.clone());
                        self.probe = Some((key.0.clone(), key.1.clone(), net));
                    }
                }
                _ => {
                    self.lobby.clear();
                    self.probe_want = Some((key, now));
                    return;
                }
            }
        }
        let Some((addr, _, net)) = self.probe.as_ref() else {
            return;
        };
        let addr = addr.clone();
        loop {
            let ev = match net.rx.try_recv() {
                Ok(ev) => ev,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    crate::net::NetEvent::Lost("Связь с хостом потеряна.".into())
                }
            };
            match ev {
                crate::net::NetEvent::Msg(m, _) => {
                    if let mv_proto::ServerMsg::Waiting {
                        day,
                        players,
                        joining,
                        free,
                        delta: false,
                        ..
                    } = *m
                    {
                        self.lobby = lobby_line(day, &players, &joining, &free, &self.name);
                    } else if let mv_proto::ServerMsg::Error(e) = *m {
                        self.lobby = format!("Хост {addr}: {e}");
                        self.probe = None;
                        self.probe_refused = Some(key);
                        return;
                    } else if let mv_proto::ServerMsg::PasswordNeeded { wrong } = *m {
                        self.lobby = format!("Хост {addr}: {}", crate::net::password_text(wrong));
                        // Редактор входа не запрашивает пароль повторно.
                        self.probe = None;
                        self.probe_refused = Some(key);
                        return;
                    }
                }
                // Хост не отвечает — и где вписать адрес.
                crate::net::NetEvent::Lost(e) => {
                    self.lobby = format!(
                        "{e} Адрес хоста — строка «Хост» слева: щёлкните её и впишите IP:27215 (Tab — имя или \
                         адрес)."
                    );
                    self.probe = None;
                    self.probe_want = Some((key, now));
                    return;
                }
            }
        }
    }

    /// Кадр: выдвижная панель едет на 10 точек за 10 мс.
    pub fn tick(&mut self, form: &mut Form, now: u64) {
        self.probe_tick(now);
        if self.rules.shown {
            self.rules.tick(form, now);
        }
        let last = *self.last_tick.get_or_insert(now);
        let steps = (now.saturating_sub(last) / SLIDE_MS) as i32;
        if steps == 0 {
            return;
        }
        self.last_tick = Some(last + steps as u64 * SLIDE_MS);
        let target = if self.open { 0 } else { PANEL_UP };
        if self.panel_y == target {
            return;
        }
        let d = 10 * steps;
        self.panel_y = if target > self.panel_y {
            (self.panel_y + d).min(target)
        } else {
            (self.panel_y - d).max(target)
        };
        if let Some(id) = form.find("PanelLevel") {
            form.nodes[id].pos.1 = self.panel_y;
        }
        self.show_groups(form);
        form.relayout();
    }

    /// Нажатие кнопки `name`.
    pub fn press(&mut self, form: &mut Form, res: &Res, name: &str) -> Option<Out> {
        match name {
            // «Войти»: имя и адрес; выбор хоста (сложность, правила) не нужен, `newgame.txt` не пишется.
            "Ok" if self.join.is_some() => {
                let a = self.join.clone().unwrap_or_default();
                if !self.valid_name() || a.trim().is_empty() {
                    return None;
                }
                // Тесты профиль пользователя не трогают.
                if let Some(p) = join_file().filter(|_| !cfg!(test)) {
                    if let Some(d) = p.parent() {
                        let _ = std::fs::create_dir_all(d);
                    }
                    let _ = std::fs::write(p, format!("{}\n{}", a.trim(), self.name.trim()));
                }
                return Some(Out::Start);
            }
            // «Тонкая настройка» включена, панель ещё закрыта — первое «ОК» открывает её.
            "Ok" if self.valid_name() && self.custom && !self.rules.shown => {
                self.rules.show(form, true);
                return None;
            }
            "Ok" if self.valid_name() => {
                self.save();
                return Some(Out::Start);
            }
            "Cancel" | "ButCloseExt" if self.rules.shown => {
                self.rules.show(form, false);
                return None;
            }
            "Cancel" => return Some(Out::Close),
            "ButReset" => {
                self.rules.reset(form);
                return None;
            }
            "FaceLeft" | "FaceRight" | "CaptainI" | "CaptainA" => {
                self.face = portrait_step(self.face, self.faces[self.race], name);
            }
            // Стрелки и «Выборочно» переключают панель, на ходу — сразу обратно.
            "LevelOpen" | "LevelUser" | "LevelClose" => self.open = !self.open,
            "ButExtended" => self.custom = !self.custom,
            "MvIronWill" => self.iron = !self.iron,
            n => {
                if let Some(r) = n
                    .strip_prefix("Race")
                    .and_then(|r| RACES.iter().position(|x| *x == r))
                {
                    if r != self.race {
                        self.race = r;
                        self.face = 0;
                        if !self.name_edited {
                            self.random_name();
                        }
                    }
                    // Щелчок по расе — фокус имени, каретка в конец.
                    self.name_focus = true;
                    self.addr_focus = false;
                    self.name_pos = self.name.chars().count();
                } else if self.backgrounds.is_some() && n == "CharSwitch" {
                    self.alternate = !self.alternate;
                    self.chr = 1;
                } else if let Some(c) = n
                    .strip_prefix(if self.alternate { "AltChar" } else { "Char" })
                    .and_then(|c| c.parse::<u8>().ok())
                    .filter(|n| (1..=5).contains(n))
                {
                    self.chr = c;
                } else if let Some(s) = n.strip_prefix("Skill").and_then(|s| s.parse::<u8>().ok()) {
                    if !self.open {
                        pick(&mut self.skills, &mut self.skill_slot, s - 1);
                    }
                } else if let Some(c) = n.strip_prefix("Item").and_then(|c| c.parse::<u8>().ok()) {
                    if !self.open {
                        pick(&mut self.items, &mut self.item_slot, c);
                    }
                } else if let Some((k, g)) = n
                    .strip_prefix("Level")
                    .and_then(|r| r.split_once('_'))
                    .and_then(|(k, g)| Some((k.parse::<u8>().ok()?, g.parse::<usize>().ok()?)))
                {
                    if g < 8 && (1..=4).contains(&k) {
                        (self.first[g], self.levels[g]) =
                            group_press(self.first[g], k, self.ctrl_shift);
                    }
                } else if let Some(k) = n.strip_prefix("Level").and_then(|k| k.parse::<u8>().ok())
                    && (1..=4).contains(&k)
                {
                    self.levels = [k - 1; 8];
                    self.first = self.levels.map(first_of);
                    // Двойной щелчок по готовому уровню — ещё и панель, как «Выборочно».
                    let now = std::time::Instant::now();
                    let double = self.preset_click.take().is_some_and(|(p, at)| {
                        p == k && now.duration_since(at).as_millis() < DOUBLE_MS
                    });
                    if double {
                        self.open = !self.open;
                    } else {
                        self.preset_click = Some((k, now));
                    }
                }
            }
        }
        self.fill(form, res);
        None
    }

    /// Клавиши: `Enter` — «ОК», `Esc` — «Отмена», ввод имени (не длиннее 13, без `< > { }`).
    pub fn key(
        &mut self,
        form: &mut Form,
        res: &Res,
        code: &str,
        text: &str,
        mods: bool,
    ) -> Option<Out> {
        match code {
            "Enter" | "NumpadEnter" if !mods => return self.press(form, res, "Ok"),
            "Escape" if !mods => return self.press(form, res, "Cancel"),
            _ if self.rules.shown => return None,
            // `Ctrl+Shift+→` / `←` — все восемь уровней +1 / −1. У входящего сложность — дело хоста.
            "ArrowRight" | "ArrowLeft" if self.ctrl_shift && self.join.is_none() => {
                let up = code == "ArrowRight";
                self.levels = self.levels.map(|l| {
                    if up {
                        (l + 1).min(LEVEL_MAX)
                    } else {
                        l.saturating_sub(1)
                    }
                });
                self.first = self.levels.map(first_of);
            }
            "Tab" if self.join.is_some() => {
                self.addr_focus = !self.addr_focus;
                self.name_focus = true;
            }
            // `Ctrl+V` — вставить первую строку буфера обмена в поле под вводом (адрес хоста от друга, имя). `Shift+V`
            // набирает «V».
            "KeyV" if self.ctrl && !self.ctrl_shift => {
                let t = crate::clipboard::one_line(&crate::clipboard::get_text()?);
                let t = t.trim();
                if self.addr_focus {
                    let a = self.join.as_mut()?;
                    *a = t
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(*c))
                        .take(ADDR_MAX)
                        .collect();
                    self.addr_pos = a.chars().count();
                } else {
                    self.name = ranger_name(t);
                    self.name_pos = self.name.chars().count();
                    self.name_edited = true;
                    self.name_focus = true;
                }
            }
            "Backspace" | "Delete" | "ArrowLeft" | "ArrowRight" | "Home" | "End"
                if self.addr_focus =>
            {
                let a = self.join.as_mut()?;
                crate::forms::edit::key(a, &mut self.addr_pos, code, mods);
            }
            "Backspace" | "Delete" | "ArrowLeft" | "ArrowRight" | "Home" | "End" => {
                let before = self.name.clone();
                crate::forms::edit::key(&mut self.name, &mut self.name_pos, code, mods);
                self.name_edited |= self.name != before;
                self.name_focus = true;
            }
            // Буквы с `Ctrl` в поля не вводятся; с `Ctrl+Shift` ими набирают чит-код.
            _ if self.ctrl || self.ctrl_shift => return None,
            _ if self.addr_focus => {
                let a = self.join.as_mut()?;
                let add: String = text
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(*c))
                    .collect();
                if add.is_empty() {
                    return None;
                }
                for c in add.chars() {
                    crate::forms::edit::insert(a, &mut self.addr_pos, c, ADDR_MAX);
                }
            }
            _ => {
                let add: String = text
                    .chars()
                    .filter(|c| !c.is_control() && !"<>{}".contains(*c))
                    .collect();
                if add.is_empty() {
                    return None;
                }
                for c in add.chars() {
                    crate::forms::edit::insert(&mut self.name, &mut self.name_pos, c, NAME_MAX);
                }
                self.name_edited = true;
                self.name_focus = true;
            }
        }
        self.fill(form, res);
        None
    }

    /// Записать `newgame.txt`: известные ключи — на свои места, новые — в конец; блок `CustomRules` не трогается.
    fn save(&self) {
        let Some(path) = file_path().filter(|_| !cfg!(test)) else {
            return;
        };
        let old = std::fs::read(&path).unwrap_or_default();
        let text: String = old.iter().map(|&b| encoding_cp1251(b)).collect();
        let name = if self.name_edited {
            self.name.clone()
        } else {
            String::new()
        };
        let mut vals: Vec<(String, String)> = vec![
            ("Name".into(), name),
            (
                "IronWill".into(),
                if self.iron { "True" } else { "False" }.into(),
            ),
            ("Race".into(), RACES[self.race].into()),
            ("Char".into(), self.chr.to_string()),
            ("Face".into(), self.face.to_string()),
            ("Skill1".into(), self.skills[0].to_string()),
            ("Skill2".into(), self.skills[1].to_string()),
            ("Item1".into(), self.items[0].to_string()),
            ("Item2".into(), self.items[1].to_string()),
        ];
        for (k, l) in self.levels.iter().enumerate() {
            vals.push((format!("Level{k}"), l.to_string()));
        }
        vals.push((
            "UseCustomRules".into(),
            if self.custom { "True" } else { "False" }.into(),
        ));
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        for (k, v) in vals {
            let pre = format!("{k}=");
            match lines.iter_mut().find(|l| l.starts_with(&pre)) {
                Some(l) => *l = format!("{k}={v}"),
                None => lines.push(format!("{k}={v}")),
            }
        }
        // Блок `CustomRules`: ключи на своих местах, новые — в конец блока; блока нет — в конец файла.
        let start = match lines
            .iter()
            .position(|l| l.trim_start().starts_with("CustomRules"))
        {
            Some(i) => i,
            None => {
                lines.push("CustomRules ^{".into());
                lines.push("}".into());
                lines.len() - 2
            }
        };
        for (k, v) in self.rules.file_block() {
            let end = (start + 1..lines.len())
                .find(|&i| lines[i].trim() == "}")
                .unwrap_or(lines.len());
            let pre = format!("\t{k}=");
            match (start + 1..end).find(|&i| lines[i].starts_with(&pre)) {
                Some(i) => lines[i] = format!("\t{k}={v}"),
                None => lines.insert(end, format!("\t{k}={v}")),
            }
        }
        let out: Vec<u8> = lines
            .join("\r\n")
            .chars()
            .flat_map(cp1251_byte)
            .chain(*b"\r\n")
            .collect();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, out) {
            eprintln!("newgame.txt: {e}");
        }
    }
}

/// Длина адреса хоста в режиме «Войти».
const ADDR_MAX: usize = 40;
/// Подпись поля адреса хоста в окне «Войти».
const ADDR_LABEL: &str = "Хост: ";

/// Выбор двух разных: уже выбранный — текущий слот; иначе — в текущий слот.
fn pick(sel: &mut [u8; 2], slot: &mut usize, v: u8) {
    match sel.iter().position(|&x| x == v) {
        Some(i) => *slot = i,
        None => sel[*slot] = v,
    }
}

/// Подпись уровня `v` группы `g`.
fn group_label(lang: &dyn Fn(&str) -> String, g: usize, v: u8) -> (String, [u8; 3]) {
    match v {
        0 => (
            lang(&format!("FormGameSet2.Common.NameGroup{g}Easy")),
            [0, 255, 0],
        ),
        1 => (
            lang(&format!("FormGameSet2.Common.NameGroup{g}Normal")),
            [254, 255, 255],
        ),
        2 => (
            lang(&format!("FormGameSet2.Common.NameGroup{g}Hard")),
            [255, 240, 100],
        ),
        3 => (
            lang(&format!("FormGameSet2.Common.NameGroup{g}Expert")),
            [255, 166, 0],
        ),
        _ => (
            format!("{}%", (u32::from(v) + 1) * 50),
            [255, (166 - 166 * (u32::from(v.min(9)) - 3) / 6) as u8, 0],
        ),
    }
}

/// Ключ подсказки кнопки группы `g` (1…8) с уровнем `v`: `HelpGroup<g>{Easy,Normal,Hard,Expert}`; при `v ≥ 4` —
/// `Expert` и «+» в конце — знак [`NewGame::help`] дописать «+» к тексту.
fn group_help(g: usize, v: u8) -> String {
    let level = match v {
        0 => "Easy",
        1 => "Normal",
        2 => "Hard",
        3 => "Expert",
        _ => "Expert+",
    };
    format!("FormGameSet2.Common.HelpGroup{g}{level}")
}

fn down(form: &mut Form, name: &str, on: bool) {
    if let Some(id) = form.find(name) {
        form.nodes[id].btn.down = on;
    }
}

pub(crate) fn encoding_cp1251(b: u8) -> char {
    encoding_rs::WINDOWS_1251
        .decode_without_bom_handling(&[b])
        .0
        .chars()
        .next()
        .unwrap_or('?')
}

pub(crate) fn cp1251_byte(c: char) -> Vec<u8> {
    let mut buf = [0; 4];
    let (bytes, _, unmappable) = encoding_rs::WINDOWS_1251.encode(c.encode_utf8(&mut buf));
    if unmappable {
        vec![b'?']
    } else {
        bytes.into_owned()
    }
}
