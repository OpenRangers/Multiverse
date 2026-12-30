//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.
//!
//! Строки директории и лобби MatrixNet: поля через `|`, строка — UTF-8 до `\n`.
//! Здесь только разбор и сборка; соединения — [`super::link`], правила комнаты — [`super::lobby`].

/// Версия протокола директории (`DIR_VER`): `HELLO|3|…` → `OK|3|<имя сервера>`; чужая — `BADVER|<n>`.
pub const DIR_VER: &str = "3";
/// Версия протокола LAN-лобби (`LOBBY_VER`): в `JOIN`, чужая — `BADVER`.
pub const LOBBY_VER: &str = "2";
/// Порт LAN-боя хозяина (`LAN_PORT`); лобби слушает следующий.
pub const LAN_PORT: u16 = 27960;
/// Общий сервер классического комплекта (`DEFAULT_SERVER`).
pub const DEFAULT_SERVER: &str = "";
/// Порт директории без явного (`ServerAddr`).
pub const DIR_PORT: u16 = 27950;
/// Длина строки чата (`CHAT_MAX`, как режет сервер).
pub const CHAT_MAX: usize = 200;
/// Строка лобби длиннее — обрыв соединения (`LOBBY_LINE_MAX`).
pub const LINE_MAX: usize = 64 * 1024;
/// Сторон у карты не больше (`Th.MaxSides`, `FL_SIDE_MAX` движка).
pub const MAX_SIDES: usize = 8;
/// Мест человека за сторону не больше (`Proto.SeatsPerSide`).
pub const SEATS_PER_SIDE: usize = 4;

/// Цветов в палитре сторон (`Th.SideColor`, палитра движка `g_FLPalette`): номера 1…20.
pub const PALETTE: usize = 20;

/// Названия цветов сторон по номеру цвета палитры 1…20 (`Th.SideName`).
pub const SIDE_NAMES: [&str; PALETTE + 1] = [
    "-",
    "Жёлтые",
    "Красные",
    "Синие",
    "Зелёные",
    "Фиолетовые",
    "Оранжевые",
    "Бирюзовые",
    "Белые",
    "Розовые",
    "Чёрные",
    "Мажента",
    "Лаймовые",
    "Серые",
    "Светло-серые",
    "Коричневые",
    "Бордовые",
    "Оливковые",
    "Индиго",
    "Голубые",
    "Светло-жёлтые",
];

/// Цвета сторон по номеру цвета палитры 1…20 (`Th.SideColor`).
pub const SIDE_RGB: [[u8; 3]; PALETTE + 1] = [
    [128, 128, 128],
    [228, 192, 40],
    [206, 58, 44],
    [64, 110, 224],
    [56, 168, 76],
    [150, 70, 210],
    [234, 84, 24],
    [40, 200, 186],
    [232, 232, 232],
    [236, 104, 180],
    [52, 52, 58],
    [214, 40, 214],
    [160, 230, 40],
    [140, 140, 145],
    [192, 194, 198],
    [130, 80, 40],
    [128, 20, 40],
    [128, 128, 40],
    [75, 40, 160],
    [110, 190, 245],
    [245, 235, 150],
];

/// Любой цвет (`Th.AnyColor`, `FL_COLOR_ANY` движка): `ANY_COLOR + 0xRRGGBB` вместо номера палитры.
pub const ANY_COLOR: i32 = 0x100_0000;

/// Текст для поля строки (`Sanitize`): `|` → `/`, `;` и `,` → `.`, `\r` выбрасывается, `\n` → пробел. Порядок замен
/// как у лаунчера (`;` сперва становится `,`, потом `.`).
pub fn sanitize(s: &str) -> String {
    s.replace('|', "/")
        .replace(';', ",")
        .replace(',', ".")
        .replace('\r', "")
        .replace('\n', " ")
}

/// Адрес сервера из поля (`ServerAddr`): хост и порт, без порта — 27950; `None` — пусто.
pub fn server_addr(text: &str) -> Option<(String, u16)> {
    let mut host = text.trim().to_string();
    let mut port = DIR_PORT;
    if let Some(colon) = host.rfind(':').filter(|&c| c > 0)
        && let Ok(p) = host[colon + 1..].parse::<u16>()
    {
        port = p;
        host.truncate(colon);
    }
    (!host.is_empty()).then_some((host, port))
}

/// Имя места в бою (`NameArg`, `Proto.SeatName`): без кавычек и обратных косых, не длиннее 15.
pub fn seat_name(name: &str) -> String {
    name.replace(['"', '\\'], "").chars().take(15).collect()
}

/// Название карты для `-planet` (`PlanetArg`): без кавычек и обратных косых; нет — `?`.
pub fn planet_arg(title: &str) -> String {
    title.replace(['"', '\\'], "")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomInfo {
    pub id: i32,
    pub title: String,
    pub map_file: String,
    pub map_title: String,
    pub humans: i32,
    pub max: i32,
    /// `lobby` — набор игроков, `battle` — идёт бой.
    pub state: String,
    pub spectators: i32,
    pub locked: bool,
    pub build: String,
    pub exe: String,
    pub mods: String,
}

fn int(s: &str) -> i32 {
    s.trim().parse().unwrap_or(0)
}

impl RoomInfo {
    /// Разбор строки `ROOM` по полям (`RoomInfo.Parse`); короче восьми полей — `None`.
    pub fn parse(t: &[&str]) -> Option<Self> {
        if t.len() < 8 {
            return None;
        }
        let at = |i: usize| t.get(i).map_or(String::new(), |s| s.to_string());
        Some(Self {
            id: int(t[1]),
            title: at(2),
            map_file: at(3),
            map_title: at(4),
            humans: int(t[5]),
            max: int(t[6]),
            state: at(7),
            spectators: t.get(8).map_or(0, |s| int(s)),
            locked: t.get(9).is_some_and(|s| *s == "1"),
            build: at(10),
            exe: at(11),
            mods: at(12),
        })
    }

    pub fn build_fits(&self, exe: &str, engine: &str) -> bool {
        if !self.exe.is_empty() && !exe.is_empty() {
            return self.exe == exe;
        }
        self.build.is_empty() || engine.is_empty() || self.build == engine
    }

    pub fn in_battle(&self) -> bool {
        self.state == "battle"
    }
}

/// Место лобби (`Slot`): сторона, вид (`O` открыто, `A` ИИ, `C` закрыто, `H` хозяин LAN, `P` игрок), команда (0 — без
/// команды), готовность, имя.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub side: i32,
    pub kind: char,
    pub team: i32,
    pub ready: bool,
    pub name: String,
}

impl Slot {
    pub fn open(side: i32) -> Self {
        Self {
            side,
            kind: 'O',
            team: 0,
            ready: false,
            name: String::new(),
        }
    }

    /// Место занято человеком.
    pub fn human(&self) -> bool {
        matches!(self.kind, 'P' | 'H')
    }
}

/// Поле мест `STATE` (`ParseSlots`): `side,kind,team,ready,name` через `;`; строка короче пяти полей пропускается.
pub fn parse_slots(field: &str) -> Vec<Slot> {
    field
        .split(';')
        .filter(|r| !r.is_empty())
        .filter_map(|row| {
            let f: Vec<&str> = row.split(',').collect();
            if f.len() < 5 {
                return None;
            }
            Some(Slot {
                side: int(f[0]),
                kind: f[1].chars().next().unwrap_or('O'),
                team: int(f[2]),
                ready: f[3] == "1",
                name: f[4].to_string(),
            })
        })
        .collect()
}

/// Поле мест для `STATE` LAN-хозяина (`StateLine`).
pub fn slots_wire(slots: &[Slot]) -> String {
    slots
        .iter()
        .map(|s| {
            format!(
                "{},{},{},{},{}",
                s.side,
                s.kind,
                s.team,
                u8::from(s.ready),
                sanitize(&s.name)
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// Состояние комнаты (`STATE|map|maptitle|0|seed|port|slots|spectators|options`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub map_file: String,
    pub map_title: String,
    pub seed: i32,
    /// Порт матча (на сервере — его порт боя, у LAN-хозяина — порт LAN).
    pub port: u16,
    pub slots: Vec<Slot>,
    pub spectators: Vec<String>,
    /// Ручное управление роботами запрещено (`nm=1`).
    pub no_manual: bool,
    /// Комната с паролем (`pw=1`).
    pub locked: bool,
    /// Комната знает закрытые места (`cl=1`): место ИИ берётся как свободное, кнопка ИИ идёт дальше в «закрыто».
    pub cl: bool,
    /// Цвета сторон 1…8 (`colors=`); нет поля — свои цвета сторон.
    pub colors: [i32; MAX_SIDES + 1],
    /// Комната знает цвета сторон (`colors=` в `STATE`; хозяин LAN шлёт всегда): старый сервер `OPT|colors` не знает.
    pub colors_known: bool,
    /// Правила матча словами (`rules=`), пусто — умолчания.
    pub rules: String,
    /// Моды боя комнаты, пусто — без модов; `mods_said` — поле есть (старый сервер молчит).
    pub mods: String,
    pub mods_said: bool,
    /// Случайная карта (`gen=1`), генерируется сейчас (`genbusy=1`), генератор есть (`genok=1`), комната берёт
    /// настройки генерации (`gencfg=1`: `GENSET`, `GENNOW`, `GENPROG`) и сами настройки (`genset=`).
    pub gen_map: bool,
    pub gen_busy: bool,
    pub gen_ok: bool,
    pub gen_cfg: bool,
    pub gen_set: Option<super::mapgen::GenOpts>,
    /// Комната раздаёт свои карты (`cm=1`) и уже имеет файл этой (`cmup=1`).
    pub cm: bool,
    pub cm_up: bool,
    /// Хозяин LAN раздаёт файлы своих модов боя гостям по спискам сервера (`lm=1`).
    pub lm: bool,
}

/// Цвета сторон по умолчанию: каждая сторона — свой цвет.
pub fn default_colors() -> [i32; MAX_SIDES + 1] {
    std::array::from_fn(|i| i as i32)
}

impl State {
    /// Разбор `STATE` по полям; меньше семи — `None`.
    pub fn parse(t: &[&str]) -> Option<Self> {
        if t.len() < 7 {
            return None;
        }
        let mut s = Self {
            map_file: t[1].to_string(),
            map_title: t[2].to_string(),
            seed: int(t[4]),
            port: t[5].trim().parse().unwrap_or(0),
            slots: parse_slots(t[6]),
            spectators: t
                .get(7)
                .filter(|f| !f.is_empty())
                .map(|f| f.split(';').map(str::to_string).collect())
                .unwrap_or_default(),
            colors: default_colors(),
            ..Self::default()
        };
        for kv in t.get(8).copied().unwrap_or("").split(';') {
            match kv {
                "nm=1" => s.no_manual = true,
                "pw=1" => s.locked = true,
                "cl=1" => s.cl = true,
                "gen=1" => s.gen_map = true,
                "genbusy=1" => s.gen_busy = true,
                "genok=1" => s.gen_ok = true,
                "gencfg=1" => s.gen_cfg = true,
                "cm=1" => s.cm = true,
                "cmup=1" => s.cm_up = true,
                "lm=1" => s.lm = true,
                _ => {}
            }
            if let Some(g) = kv.strip_prefix("genset=") {
                s.gen_set = super::mapgen::GenOpts::from_wire(g);
            }
            if let Some(c) = kv.strip_prefix("colors=") {
                s.colors_known = true;
                for (i, v) in c.split(',').take(MAX_SIDES).enumerate() {
                    if let Ok(v) = v.trim().parse::<i32>()
                        && color_valid(v)
                    {
                        s.colors[i + 1] = v;
                    }
                }
            }
            if let Some(r) = kv.strip_prefix("rules=") {
                s.rules = r.to_string();
            }
            if let Some(m) = kv.strip_prefix("mods=") {
                s.mods = m.to_string();
                s.mods_said = true;
            }
        }
        Some(s)
    }

    /// Ключ `-sidecolors` движку: ничего, когда у каждой стороны свой цвет (`SideColorsArg`).
    pub fn side_colors_arg(&self) -> Option<String> {
        (1..=MAX_SIDES)
            .any(|i| self.colors[i] != i as i32)
            .then(|| {
                (1..=MAX_SIDES)
                    .map(|i| self.colors[i].to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            })
    }

    /// Туман войны (`fg:1` в правилах): каждому движку ключом `-fog`.
    pub fn fog(&self) -> bool {
        rules_fog(&self.rules)
    }

    /// Правила матча комнаты разобранными.
    pub fn rules(&self) -> Rules {
        Rules::parse(&self.rules)
    }
}

pub fn color_valid(c: i32) -> bool {
    (1..=PALETTE as i32).contains(&c) || (ANY_COLOR..=ANY_COLOR + 0xFF_FFFF).contains(&c)
}

/// Название цвета: палитры — своё, любой — «свой #RRGGBB».
pub fn color_name(c: i32) -> String {
    if (ANY_COLOR..=ANY_COLOR + 0xFF_FFFF).contains(&c) {
        return format!("свой #{:06X}", c - ANY_COLOR);
    }
    SIDE_NAMES
        .get(usize::try_from(c).unwrap_or(0))
        .unwrap_or(&SIDE_NAMES[0])
        .to_string()
}

/// Свой цвет из шести шестнадцатеричных цифр (`RRGGBB`, можно с `#`).
pub fn any_color(hex: &str) -> Option<i32> {
    let h = hex.trim().trim_start_matches('#');
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| i32::from_str_radix(h, 16).ok())
        .flatten()
        .map(|v| ANY_COLOR + v)
}

/// Цвет стороне `side` по правилу сервера (`Lobby.SetSideColor`): цвет, который носит другая сторона, переходит к ней.
pub fn set_side_color(colors: &mut [i32; MAX_SIDES + 1], side: usize, c: i32) {
    if !(1..=MAX_SIDES).contains(&side) || !color_valid(c) {
        return;
    }
    for i in 1..=MAX_SIDES {
        if i != side && colors[i] == c {
            colors[i] = colors[side];
        }
    }
    colors[side] = c;
}

/// Цвет надписи стороны: тёмный цвет (чёрные, бордовые, индиго) поднят до читаемого на тёмной строке.
pub fn color_text_rgb(c: i32) -> [u8; 3] {
    let [r, g, b] = color_rgb(c);
    let luma = (u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b)) / 10;
    if luma >= 90 {
        return [r, g, b];
    }
    let up = |v: u8| v.saturating_add((90 - luma) as u8);
    [up(r), up(g), up(b)]
}

/// Цвет стороны для надписи: палитра 1…20 — своя таблица, любой — из числа, прочие — серый.
pub fn color_rgb(c: i32) -> [u8; 3] {
    if (ANY_COLOR..=ANY_COLOR + 0xFF_FFFF).contains(&c) {
        let v = c - ANY_COLOR;
        return [(v >> 16) as u8, (v >> 8) as u8, v as u8];
    }
    SIDE_RGB
        .get(usize::try_from(c).unwrap_or(0))
        .copied()
        .unwrap_or(SIDE_RGB[0])
}

/// `fg:1` среди слов правил (`MatchRules.Parse`).
pub fn rules_fog(words: &str) -> bool {
    Rules::parse(words).fog
}

/// Правила матча комнаты (`LobbyRules` лаунчера — двойник `MatchRules` сервера и `FLRules.cpp` движка): те же слова,
/// умолчания и порядок. Самонаведение и вертолёты стали модами комнаты: окно правил их не задаёт, разбор хранит.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub homing_off: bool,
    pub alt_balance: bool,
    pub no_flyers: bool,
    /// Здания вышедшего из боя взрываются (иначе — нейтральны).
    pub leave_kill: bool,
    /// Туман войны: рисунок каждого движка (ключ `-fog`), не в `HELLO` матча.
    pub fog: bool,
    pub start_pct: i32,
    pub income_pct: i32,
    /// Запрещённые детали: бит k−1 — оружие вида k, бит 16+k−1 — голова вида k.
    pub banned: u32,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            homing_off: false,
            alt_balance: false,
            no_flyers: false,
            leave_kill: false,
            fog: false,
            start_pct: 100,
            income_pct: 100,
            banned: 0,
        }
    }
}

/// Стартовые ресурсы на выбор (`LobbyRules.StartChoices`), доля от данного картой.
pub const START_CHOICES: [i32; 7] = [100, 200, 150, 75, 50, 25, 10];
/// Доход заводов и баз на выбор (`IncomeChoices`).
pub const INCOME_CHOICES: [i32; 6] = [100, 50, 75, 150, 200, 300];
/// Детали, которые можно запретить (`PartNames`), и их биты (`PartBits`).
pub const PART_NAMES: [&str; 14] = [
    "Пулемёт",
    "Пушка",
    "Ракеты",
    "Огнемёт",
    "Миномёт",
    "Лазер",
    "Бомба",
    "Плазма",
    "Разрядник",
    "Ремонтник",
    "Блокиратор",
    "Динамо",
    "Локатор",
    "Файервол",
];
pub const PART_BITS: [u32; 14] = [
    1 << 0,
    1 << 1,
    1 << 2,
    1 << 3,
    1 << 4,
    1 << 5,
    1 << 6,
    1 << 7,
    1 << 8,
    1 << 9,
    1 << 16,
    1 << 17,
    1 << 18,
    1 << 19,
];

impl Rules {
    /// Разбор слов `ключ:число` через запятую (`LobbyRules.Parse`): `ban` — шестнадцатеричное, доли — 10…1000 %.
    pub fn parse(words: &str) -> Self {
        let mut r = Self::default();
        for item in words.split(',') {
            let Some((k, v)) = item.split_once(':') else {
                continue;
            };
            if k.is_empty() {
                continue;
            }
            if k == "ban" {
                if let Ok(b) = u32::from_str_radix(v.trim(), 16) {
                    r.banned = b;
                }
                continue;
            }
            let Ok(n) = v.trim().parse::<i32>() else {
                continue;
            };
            match k {
                "hm" => r.homing_off = n != 0,
                "ab" => r.alt_balance = n != 0,
                "nf" => r.no_flyers = n != 0,
                "lk" => r.leave_kill = n != 0,
                "sr" => r.start_pct = n.clamp(10, 1000),
                "in" => r.income_pct = n.clamp(10, 1000),
                "fg" => r.fog = n != 0,
                _ => {}
            }
        }
        r
    }

    /// Слова для `OPT|rules|…`, `rules=` и ключа `-rules` (`Wire`): только отличия от умолчаний, пусто — умолчания.
    pub fn wire(&self) -> String {
        let mut w: Vec<String> = Vec::new();
        if self.homing_off {
            w.push("hm:1".into());
        }
        if self.alt_balance {
            w.push("ab:1".into());
        }
        if self.no_flyers {
            w.push("nf:1".into());
        }
        if self.leave_kill {
            w.push("lk:1".into());
        }
        if self.start_pct != 100 {
            w.push(format!("sr:{}", self.start_pct));
        }
        if self.income_pct != 100 {
            w.push(format!("in:{}", self.income_pct));
        }
        if self.banned != 0 {
            w.push(format!("ban:{:x}", self.banned));
        }
        if self.fog {
            w.push("fg:1".into());
        }
        w.join(",")
    }

    /// Правила словами для чата (`Say`, сервер говорит то же — `Directory.RulesSay`).
    pub fn say(&self) -> String {
        let mut w: Vec<String> = Vec::new();
        if self.homing_off {
            w.push("ракеты без самонаведения".into());
        }
        if self.alt_balance {
            w.push("альтернативный баланс".into());
        }
        if self.no_flyers {
            w.push("без вертолётов".into());
        }
        if self.start_pct != 100 {
            w.push(format!("стартовые ресурсы {}%", self.start_pct));
        }
        if self.income_pct != 100 {
            w.push(format!("доход {}%", self.income_pct));
        }
        if self.banned != 0 {
            w.push("есть запрещённые детали".into());
        }
        if self.fog {
            w.push("туман войны".into());
        }
        w.push(
            if self.leave_kill {
                "ушедший взрывает базу"
            } else {
                "здания ушедшего нейтральны"
            }
            .into(),
        );
        w.join(", ")
    }
}

/// Есть враждующая пара — бой возможен (`EnemiesExist`): команда 0 — враг всем.
pub fn enemies_exist(slots: &[Slot]) -> bool {
    let mut teams = [0i32; MAX_SIDES + 1];
    for s in slots {
        if (1..=MAX_SIDES as i32).contains(&s.side) {
            teams[s.side as usize] = s.team;
        }
    }
    let team = |side: i32| teams.get(side as usize).copied().unwrap_or(0);
    for (i, a) in slots.iter().enumerate() {
        for b in &slots[i + 1..] {
            let (x, y) = (team(a.side), team(b.side));
            if x == 0 || y == 0 || x != y {
                return true;
            }
        }
    }
    false
}

/// Опции комнаты LAN-хозяина для `STATE`.
#[derive(Clone, Debug, Default)]
pub struct HostOpts<'a> {
    pub nm: bool,
    pub gen_map: bool,
    pub gen_busy: bool,
    pub gen_ok: bool,
    pub gen_set: super::mapgen::GenOpts,
    /// Цвета сторон 1…8 (`colors=`).
    pub colors: Option<&'a [i32; MAX_SIDES + 1]>,
    /// Набор боя хозяина и его отпечаток (`modsfp=`).
    pub mods: &'a str,
    pub mods_fp: &'a str,
    pub rules: &'a str,
    /// Хозяин раздаёт свою карту (`cmup=1`).
    pub cm_up: bool,
}

/// Строка `STATE` LAN-хозяина (`StateLine`; без раздачи модов боя): поле зрителей пустое, опции по порядку лаунчера —
/// `nm`, случайная карта (`gen`, `genbusy`, `genok`, `gencfg=1`, `genset`), цвета, правила, своя карта (`cm=1`,
/// `cmup`), `cl=1`, моды пустые.
pub fn host_state_line(
    map_file: &str,
    map_title: &str,
    seed: i32,
    port: u16,
    slots: &[Slot],
    o: &HostOpts,
) -> String {
    let def = default_colors();
    let c = o.colors.unwrap_or(&def);
    let colors = (1..=MAX_SIDES)
        .map(|i| c[i].to_string())
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "STATE|{map_file}|{}|0|{seed}|{port}|{}||nm={};gen={};genbusy={};genok={};gencfg=1;genset={};colors={colors};\
         rules={};cm=1;cmup={};lm=1;cl=1;mods={};modsfp={}",
        sanitize(map_title),
        slots_wire(slots),
        u8::from(o.nm),
        u8::from(o.gen_map),
        u8::from(o.gen_busy && o.gen_map),
        u8::from(o.gen_ok),
        o.gen_set.wire(),
        o.rules,
        u8::from(o.cm_up),
        o.mods,
        o.mods_fp,
    )
}

/// Ключи боя для места (`START`, `LauncherLobby.HandleLobbyLine`): подключиться к матчу по адресу и порту.
pub struct JoinArgs<'a> {
    pub ip: &'a str,
    pub port: u16,
    pub side: i32,
    pub record: &'a str,
    pub outdir: &'a str,
    pub planet: &'a str,
    pub spectate: bool,
    pub seat_token: &'a str,
    pub name: &'a str,
    pub side_colors: Option<String>,
    pub fog: bool,
}

impl JoinArgs<'_> {
    /// Ключи по порядку лаунчера: `-join ip:port -side N -hashlog -record … -outdir … -planet … [-spectate | -seattoken
    /// …] -name … [-sidecolors …] [-fog]`.
    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = vec![
            "-join".into(),
            format!("{}:{}", self.ip, self.port),
            "-side".into(),
            self.side.to_string(),
            "-hashlog".into(),
            "-record".into(),
            self.record.into(),
            "-outdir".into(),
            self.outdir.into(),
            "-planet".into(),
            planet_arg(self.planet),
        ];
        if self.spectate {
            a.push("-spectate".into());
        } else if !self.seat_token.is_empty() {
            a.extend(["-seattoken".into(), self.seat_token.to_string()]);
        }
        a.extend(["-name".into(), seat_name(self.name)]);
        if let Some(c) = &self.side_colors {
            a.extend(["-sidecolors".into(), c.clone()]);
        }
        if self.fog {
            a.push("-fog".into());
        }
        a
    }
}

/// Ключи боя LAN-хозяина (`HostStart`): матч на своём порту.
pub struct HostArgs<'a> {
    pub port: u16,
    pub players: i32,
    pub side: i32,
    /// Команды сторон 1…8.
    pub teams: [i32; MAX_SIDES + 1],
    pub map: &'a str,
    pub seed: i32,
    pub no_manual: bool,
    /// Несколько людей за одну сторону.
    pub shared: bool,
    pub record: &'a str,
    pub outdir: &'a str,
    pub planet: &'a str,
    pub name: &'a str,
    /// Правила матча словами (`-rules`, их движок хозяина шлёт гостям в `HELLO`); пусто — умолчания.
    pub rules: &'a str,
    pub fog: bool,
}

impl HostArgs<'_> {
    /// Ключи по порядку лаунчера: `-host port -players N -side S -teams t1,…,t8 -map … -seed …[ -nomanual][ -shared]
    /// -hashlog -record … -outdir … -planet … -name …[ -rules …][ -fog]`.
    pub fn args(&self) -> Vec<String> {
        let teams = (1..=MAX_SIDES)
            .map(|i| self.teams[i].to_string())
            .collect::<Vec<_>>()
            .join(",");
        let mut a: Vec<String> = vec![
            "-host".into(),
            self.port.to_string(),
            "-players".into(),
            self.players.to_string(),
            "-side".into(),
            self.side.to_string(),
            "-teams".into(),
            teams,
            "-map".into(),
            self.map.into(),
            "-seed".into(),
            self.seed.to_string(),
        ];
        if self.no_manual {
            a.push("-nomanual".into());
        }
        if self.shared {
            a.push("-shared".into());
        }
        a.extend([
            "-hashlog".into(),
            "-record".into(),
            self.record.into(),
            "-outdir".into(),
            self.outdir.into(),
            "-planet".into(),
            planet_arg(self.planet),
            "-name".into(),
            seat_name(self.name),
        ]);
        if !self.rules.is_empty() {
            a.extend(["-rules".into(), self.rules.to_string()]);
        }
        if self.fog {
            a.push("-fog".into());
        }
        a
    }
}

/// Разделить строку на поля (`line.Split('|')`).
pub fn fields(line: &str) -> Vec<&str> {
    line.split('|').collect()
}
