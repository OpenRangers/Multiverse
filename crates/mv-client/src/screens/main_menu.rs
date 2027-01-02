//! Главное меню `ML.MainForm`: прокрутка фона, логотипы на первом кадре,
//! ролики корабля, строка версии, кнопки и клавиши, вопрос о выходе. Раскладка при HD —
//! [`crate::forms::hd`]. Разделы меню — своими экранами (новая игра, загрузка, настройки, рекорды, достижения,
//! «об игре», планетарные и аркадные бои, текстовые квесты, моды); закрываются `Esc` или своей кнопкой закрытия.

use super::about::About;
use super::achievements::Achievements;
use super::load_battle::{self, LoadBattle, Mode};
use super::load_quest::{self, LoadQuest};
use super::menu_quest::{End, MenuQuest};
use super::mods::{self, Mods};
use super::msgbox::{Answer, Icon, MsgBox};
use super::multiplayer::{self, Multiplayer};
use super::new_game::{self, NewGame};
use super::save_load::{self, SaveLoad};
use super::score::{self, Score};
use super::settings::{self, Settings};
use crate::forms::{Event, Form, Kind, build, res::Res};
use crate::gfx::{Draw, Gfx, Inst, Pipe, TexId};
use mv_data::cfg::BlockPar;
use mv_media::Rgba;
use std::path::{Path, PathBuf};

/// Версия игры в строке `FormMain.Version`.
pub const GAME_VERSION: &str = "2.1.2500";

/// Шаг прокрутки фона, мс, и ширина картинки фона.
const SCROLL_MS: u64 = 40;
const FON_W: u64 = 4200;
const FON_H: i32 = 1600;

#[derive(Default)]
struct MenuStrip {
    source: Option<Box<Form>>,
    list: Option<Rgba>,
    texture: Option<TexId>,
}

impl MenuStrip {
    fn initial(res: &mut Res, size: (i32, i32), seed: u32) -> Self {
        let mut strip = Self::default();
        if size.1 > FON_H
            && let Some((mut f, mut load)) =
                super::jump::open_screen(res, size, 0, seed, "Load", 0.05)
        {
            load.finish(&mut f, res);
            strip.source = Some(Box::new(f));
        }
        strip
    }

    fn capture(gfx: &mut Gfx, draws: &[Draw]) -> Option<Rgba> {
        let mut image = gfx.render_image(draws).ok()?;
        image.h = image.h.checked_sub(FON_H as u32)?;
        image.px = image.px.split_off(FON_H as usize * image.w as usize * 4);
        Some(image)
    }

    fn draw(&mut self, res: &mut Res, gfx: &mut Gfx, out: &mut Vec<Draw>, list_open: bool) {
        let (w, h) = gfx.size();
        let height = h - FON_H as f32;
        if height <= 0.0 {
            self.list = None;
            return;
        }
        let mut next = None;
        if let Some(f) = self.source.as_mut() {
            let base = f.draw(res, gfx, 0);
            if res.settled() {
                next = Self::capture(gfx, &base);
                self.source = None;
            }
        } else if !list_open {
            next = self.list.take();
        }
        if let Some(image) = next {
            self.texture = Some(match self.texture {
                Some(id) => gfx.update(id, &image),
                None => gfx.upload(&image),
            });
        }
        if let Some(tex) = self.texture {
            out.push(Draw {
                tex,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [w / 2., h - height / 2.],
                    half: [w / 2., height / 2.],
                    rot: 0.,
                    color: [1.; 4],
                    extra: [0.; 4],
                    uv: [0., 0., 1., 1.],
                },
            });
        }
    }
}

/// Что делает кнопка меню.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Открыть экран `ML.<форма>`.
    Open(&'static str),
    /// Вопрос `FormMain.MsgExit`; «да» — выход из программы.
    AskExit,
    /// «Войти» в чужую партию: экран создания персонажа с адресом хоста.
    Join,
}

/// Разделы главного меню (картинки — заранее, `Res::preload`).
pub const SECTIONS: [&str; 10] = [
    "GameSettings",
    "SaveManager",
    "CfgSettings",
    "Score",
    "Achievements",
    "About",
    "LoadRobot",
    "LoadQuest",
    "LoadAB",
    "ModsManager",
];

/// Кнопка → действие.
pub fn action(button: &str) -> Option<Action> {
    Some(match button {
        "New" => Action::Open("GameSettings"),
        "Load" => Action::Open("SaveManager"),
        "Settings" => Action::Open("CfgSettings"),
        "Score" => Action::Open("Score"),
        "Achievements" => Action::Open("Achievements"),
        "About" => Action::Open("About"),
        "Exit" => Action::AskExit,
        "Join" => Action::Join,
        "LoadRobot" => Action::Open("LoadRobot"),
        "LoadQuest" => Action::Open("LoadQuest"),
        "LoadAB" => Action::Open("LoadAB"),
        "Mods" => Action::Open("ModsManager"),
        _ => return None,
    })
}

pub fn key_button(code: &str) -> Option<&'static str> {
    Some(match code {
        "KeyN" | "Enter" | "NumpadEnter" => "New",
        "KeyL" | "F3" => "Load",
        "KeyC" => "Settings",
        "Escape" => "Exit",
        "KeyR" => "LoadRobot",
        "KeyQ" => "LoadQuest",
        "KeyA" | "KeyF" => "LoadAB",
        "KeyM" => "Mods",
        "KeyJ" => "Join",
        _ => return None,
    })
}

/// Вступление и финал отсчитывают прокрутку от времени своей сцены.
pub fn scroll(t: u64) -> i32 {
    ((1 + t / SCROLL_MS) % FON_W) as i32
}

/// Один пиксель за такт без догона после пропущенных кадров.
#[derive(Default)]
struct Scroll {
    next: u64,
    x: u64,
}

impl Scroll {
    fn tick(&mut self, now: u64) -> i32 {
        if now >= self.next {
            self.x = (self.x + 1) % FON_W;
            self.next = now.saturating_add(SCROLL_MS);
        }
        self.x as i32
    }
}

/// Ролик корабля по тяге `x ∈ [0, 99]`: `≤ 49` — первый, `50…69` — второй, иначе третий (номера с нуля).
pub fn reel_of(x: u64) -> usize {
    match x {
        0..=49 => 0,
        50..=69 => 1,
        _ => 2,
    }
}

/// Счётчики нижнего ряда: планетарные бои и текстовые квесты — «пройдено/всего», аркадные бои — число карт,
/// моды — число выбранных.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub robot: (u32, u32),
    pub quest: (u32, u32),
    pub ab: u32,
    pub mods: u32,
}

/// Признаки «пройдено» из файла прохождений: CRC-32 остатка файла (со смещения 4), число `n`, `n` целых; пара
/// `(2i, 2i+1)` — номер `i`, признак — второе число. Нет файла, не сошлась сумма, обрыв — ничего не пройдено.
pub fn completed(d: &[u8]) -> Vec<bool> {
    let word = |o: usize| {
        d.get(o..o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (Some(crc), Some(n)) = (word(0), word(4)) else {
        return vec![];
    };
    if crc != mv_data::cfg::crc32(&d[4..]) {
        return vec![];
    }
    let v: Option<Vec<i32>> = (0..n as usize)
        .map(|i| word(8 + 4 * i).map(|w| w as i32))
        .collect();
    let Some(v) = v else { return vec![] };
    v.as_chunks::<2>().0.iter().map(|p| p[1] != 0).collect()
}

fn group(b: &BlockPar) -> i32 {
    b.get("Group")
        .and_then(|g| g.trim().parse().ok())
        .unwrap_or(-1)
}

pub fn counters(
    lang: &BlockPar,
    robot_done: &[bool],
    quest_done: &[bool],
    mod_cfg: &str,
) -> Counters {
    let done = |list: &[bool], n: Option<usize>| n.is_some_and(|n| list.get(n) == Some(&true));
    let blocks = |path: &str| -> Vec<(String, BlockPar)> {
        lang.block(path).map_or(vec![], |b| {
            b.blocks()
                .map(|(name, v)| (name.to_string(), v.clone()))
                .collect()
        })
    };
    let mut c = Counters::default();
    for (name, b) in blocks("RobotsMap") {
        let g = group(&b);
        c.robot.1 += u32::from((0..=2).contains(&g));
        c.robot.0 += u32::from(g > -1 && done(robot_done, load_battle::number(&name)));
    }
    for (name, b) in blocks("PlanetQuest.List") {
        let g = group(&b);
        let access = b
            .get("Access")
            .and_then(|a| a.trim().parse::<i32>().ok())
            .unwrap_or(0);
        c.quest.1 += u32::from((0..=2).contains(&g));
        c.quest.0 += u32::from(access > 0 && done(quest_done, name.parse().ok()));
    }
    c.ab = blocks("ABMap").len() as u32;
    c.mods = mod_cfg
        .lines()
        .find_map(|l| l.trim().strip_prefix("CurrentMod="))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map_or(0, |v| v.split(',').count() as u32);
    c
}

pub fn profile_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MV_PROFILE_DIR") {
        return Some(PathBuf::from(p));
    }
    Some(documents_dir()?.join("Multiverse"))
}

/// Папка «Документы» пользователя: известная папка Windows (учитывает перенаправление), иначе
/// `USERPROFILE\Documents`.
pub fn documents_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        };
        // SAFETY: строку, выделенную системой, читаем до освобождения и освобождаем один раз.
        let known = unsafe {
            SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, HANDLE::default())
                .ok()
                .map(|p| {
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
                    s
                })
        };
        if let Some(Some(s)) = known
            && !s.is_empty()
        {
            return Some(PathBuf::from(s));
        }
    }
    let home = std::env::var_os("USERPROFILE")?;
    Some(Path::new(&home).join("Documents"))
}

/// Счётчики для копии игры `game`: файлы прохождений — из папки пользователя игры.
pub fn load_counters(lang: &BlockPar, game: &Path) -> Counters {
    let read = |n: &str| {
        profile_dir()
            .and_then(|p| std::fs::read(p.join(n)).ok())
            .map(|d| completed(&d))
            .unwrap_or_default()
    };
    // Набор модов движка — тот, на котором открыты данные, а не `ModCFG.txt` установки.
    let mods = format!(
        "CurrentMod={}\r\n",
        mv_data::install::chosen_mods(game).join(", ")
    );
    counters(
        lang,
        &read("robotcomplate.dat"),
        &read("QuestComplate.dat"),
        &mods,
    )
}

/// Дорожки меню: категория `Base` блока `Music` в `Main.dat` — имя параметра — вес, значение — файл; порядок —
/// как в блоке.
pub fn music(main: &BlockPar) -> Vec<(u32, String)> {
    music_of(main, "Base")
}

/// Дорожки категории `Music.<cat>`: (вес, путь в пакетах). Имя параметра — вес; одинаковые веса в дереве — `1:0`,
/// `1:1`… (у `StarMap` 25 дорожек с весом 1), вес — до двоеточия.
pub fn music_of(main: &BlockPar, cat: &str) -> Vec<(u32, String)> {
    main.block(&format!("Music.{cat}")).map_or(vec![], |b| {
        b.params()
            .filter_map(|(name, p)| {
                if p.trim().is_empty() {
                    return None;
                }
                let digits: String = name
                    .split(':')
                    .next()?
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect();
                let w = digits.parse::<u32>().unwrap_or(0);
                Some((w, mv_data::cfg::to_vfs_path(p.trim())))
            })
            .collect()
    })
}

/// Ролик корабля: стартовая картинка и анимация с накоплением кадров — `2Ship<i>` / `2ShipA<i>`, у гаалов
/// `AnimGaalShip0<i>` / `AnimGaalShip0<i>A`.
struct Reel {
    start: Rgba,
    gai: Vec<u8>,
    /// Сдвиг кадров `.gai` от рамки стартовой картинки.
    off: (i32, i32),
    /// Последовательность 0: (кадр, мс).
    order: Vec<(u32, u32)>,
}

impl Reel {
    /// Ролик по ключам стартовой картинки `first_key` и анимации `gai_key`.
    fn load(res: &Res, first_key: &str, gai_key: &str) -> Option<Self> {
        let (_, gai) = res.bytes(gai_key)?;
        let (first_path, first) = res.bytes(first_key)?;
        let start = mv_media::decode(&first_path, &first).ok()?;
        let g = mv_media::gai::Gai::parse(&gai).ok()?;
        let (sl, st) = mv_media::gi::frame(&first).map_or((g.l, g.t), |r| (r.0, r.1));
        let order = Self::order(&g)?;
        let off = (g.l - sl, g.t - st);
        Some(Self {
            start,
            gai,
            off,
            order,
        })
    }

    fn order(g: &mv_media::gai::Gai<'_>) -> Option<Vec<(u32, u32)>> {
        if g.frames() == 0 {
            return None;
        }
        let order = g
            .seqs
            .first()
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| (0..g.frames() as u32).map(|f| (f, 50)).collect());
        Some(order)
    }

    fn period(&self) -> u64 {
        self.order.iter().map(|o| u64::from(o.1.max(1))).sum()
    }

    /// Номер шага последовательности на `t` мс от начала круга.
    fn step_at(&self, t: u64) -> usize {
        let mut t = t;
        for (k, o) in self.order.iter().enumerate() {
            let ms = u64::from(o.1.max(1));
            if t < ms {
                return k;
            }
            t -= ms;
        }
        self.order.len().saturating_sub(1)
    }

    /// Наложить шаг `k` на буфер: кадр 0 — сброс к стартовой картинке, иначе непрозрачные точки кадра поверх.
    fn apply(&self, k: usize, buf: &mut Rgba) {
        let f = self.order[k].0;
        if f == 0 {
            *buf = self.start.clone();
        }
        let Ok(g) = mv_media::gai::Gai::parse(&self.gai) else {
            return;
        };
        // Кадры роликов — разностные (вид 5): поправки к уже накопленной картинке.
        let _ = g.overlay_frame(
            f as usize,
            buf,
            i64::from(self.off.0),
            i64::from(self.off.1),
        );
    }
}

/// Корабль `AnimAddonShip` или гаалов `AnimGaalShip`: три ролика, свой буфер — кадры накапливаются по
/// ходу показа, круг целиком.
struct Ship {
    /// Элемент формы, в который ставится буфер.
    node: &'static str,
    reels: Vec<Reel>,
    cur: usize,
    /// Предыдущий выбор (повтор запрещён у второго и третьего роликов).
    prev: Option<usize>,
    buf: Rgba,
    /// Следующий шаг последовательности, который ещё не наложен.
    next: usize,
    t0: u64,
    tex: Option<TexId>,
    /// Начать заново на ближайшем кадре: открытие меню — выбор ролика, «предыдущий» сброшен.
    fresh: bool,
}

fn pick_reel(rng: &mut u64, prev: Option<usize>) -> usize {
    loop {
        let i = reel_of(u64::from(super::form_sound::rand_below(rng, 100)));
        if i == 0 || Some(i) != prev {
            return i;
        }
    }
}

impl Ship {
    fn begin(&mut self, now: u64, rng: &mut u64) {
        self.cur = pick_reel(rng, self.prev);
        self.prev = Some(self.cur);
        self.buf = self.reels[self.cur].start.clone();
        self.next = 0;
        self.t0 = now;
    }

    /// Довести буфер до времени `now`; `true` — буфер изменился.
    fn step(&mut self, now: u64, rng: &mut u64) -> bool {
        let mut dirty = false;
        loop {
            let period = self.reels[self.cur].period();
            let t = now.saturating_sub(self.t0);
            if t >= period {
                // Конец круга: следующий ролик, отсчёт — от конца прежнего.
                let end = self.t0 + period;
                self.begin(end, rng);
                dirty = true;
                continue;
            }
            let k = self.reels[self.cur].step_at(t);
            while self.next <= k {
                self.reels[self.cur].apply(self.next, &mut self.buf);
                self.next += 1;
                dirty = true;
            }
            return dirty;
        }
    }
}

/// Состояние главного меню поверх его формы (форма — у владельца: `form_view`).
pub struct MainMenu {
    /// Корабли меню: `AnimAddonShip`, при ширине от 1600 — ещё гаалы.
    ships: Vec<Ship>,
    ship_rng: u64,
    /// Сетка `AnimMain`, перестроенная под экран: на первом кадре — видеокарте.
    grid: Option<mv_media::Rgba>,
    scroll: Scroll,
    msg: Option<MsgBox>,
    /// Отказ сервера, который новее, и с какого времени он ждёт проверки обновления: есть новая версия — вместо него
    /// предложение обновиться.
    refusal: Option<(String, std::time::Instant)>,
    /// Список-выбор варианта одноимённой зависимости окна модов или ввод зерна ([`SEED_ID`]).
    dep_win: Option<super::script_ask::ScriptWin>,
    /// Сохранение партии, в котором игрок выбирает рейнджера ([`PILOT_ID`]), и имена по порядку списка.
    whose: Option<(PathBuf, Vec<String>)>,
    /// Набранное чит-кода: без партии работает один `SEED`.
    typing: mv_core::cheat::Typing,
    /// Зерно генерации кода `SEED`: живёт до создания партии, после «Отмены» и на других экранах меню тоже.
    seed: Option<u32>,
    /// Открытый раздел (`ML.<форма>`) поверх меню; меню под ним стоит.
    sub: Option<Form>,
    /// Время, на котором меню остановлено под разделом.
    frozen: Option<u64>,
    /// Серый снимок меню: кадр, размер, текстура.
    gray_bg: Option<(u64, (u32, u32), TexId)>,
    bg_mono: bool,
    strip: MenuStrip,
    /// Звуки кнопок окна и раздела — владельцу.
    pub sounds: Vec<String>,
    /// «Выход» → «да».
    pub quit: bool,
    /// Квесты из меню — код раздела `LoadQuest`.
    lq: Option<LoadQuest>,
    /// Вкладка квестов — та, что была выбрана в прошлый раз.
    quest_tab: i32,
    /// Последний запущенный квест из меню (журнал шагов).
    pub started: Option<String>,
    /// Идущий квест из меню и его экран `ML.PlanetQuest`: свой или комнаты квеста.
    quest: Option<(QuestRun, Form)>,
    /// Комната текстового квеста — мультиплеер квестов из меню: на форме `LoadQuest`.
    tq: Option<super::tq_lobby::TqLobby>,
    /// Чат комнаты на экране квеста — окно чата партии; картинка и размер кадра.
    chat: super::chat::Chat,
    chat_tex: Option<TexId>,
    chat_px: (i32, i32),
    chat_mouse: (i32, i32),
    chat_room: bool,
    quest_bars: super::pquest::Bars,
    /// О чём окно-вопрос.
    ask: Ask,
    /// Исход последнего квеста из меню (журнал шагов).
    pub quest_end: Option<End>,
    /// Из квеста вышли через вопрос: музыка затихает. Снимает звук меню.
    pub quest_left: bool,
    about: Option<About>,
    /// «Об авторах» открыты после конца игры: выход из них — в «Рекорды».
    about_score: bool,
    /// «Достижения» — список.
    ach: Option<Achievements>,
    /// «Рекорды» — таблица.
    score: Option<Score>,
    /// Планетарные или аркадные бои.
    battle: Option<LoadBattle>,
    /// Мультиплеер планетарных боёв: на форме `LoadRobot`.
    mp: Option<Multiplayer>,
    /// Лаунчер MatrixNet поверх окна: пока открыт, меню не принимает ввод.
    launcher: Option<crate::matrixnet::launcher::Run>,
    /// Лобби боя арены — мультиплеер аркадных боёв: на форме `LoadAB`.
    arena: Option<super::arena_lobby::ArenaScreen>,
    /// Бой арены начался: связь и описание — владельцу окна.
    pub arena_go: Option<(crate::arena_link::ArenaLink, Box<mv_proto::ArenaStart>)>,
    /// «Новая игра».
    newgame: Option<NewGame>,
    /// Зажаты ли `Ctrl` и `Shift` — ставит окно перед нажатием и клавишей: вместе — уровни сложности выше 3 и набор кода; сам `Ctrl` — `Ctrl+C`, `Ctrl+V` полей. По тексту клавиши `Ctrl` не узнать:
    /// winit отдаёт букву без него.
    pub ctrl: bool,
    pub shift: bool,
    /// «Загрузить».
    save: Option<SaveLoad>,
    /// «Настройки».
    settings: Option<Settings>,
    /// «Моды».
    mods: Option<Mods>,
    /// Папка установки и язык запуска: шаблон `CFG.TXT` и языки установки для настроек.
    pub game: Option<(PathBuf, String)>,
    /// Идущий планетарный бой.
    robot: Option<super::robot_battle::Battle>,
    /// Лобби «ВОЙТИ» сетевой игры: партии сервера или адрес хоста, на форме `LoadQuest`.
    party: Option<super::party_lobby::PartyLobby>,
    /// Адрес и имя для экрана создания в режиме входа — из лобби «ВОЙТИ».
    join_prefill: Option<(String, String)>,
    /// «Загрузить» выбранный сейв: владелец меню поднимает свой сервер и входит в игру.
    pub launch: Option<Launch>,
    /// Настройки просят перезапуск сессии: владелец окна открывает меню заново.
    pub restart: bool,
    /// Строка версии `LVersion` и что в ней сейчас.
    version: String,
    version_shown: String,
    download_all: bool,
    /// Вкладки экранов боёв и сложность планетарного боя — до конца запуска программы.
    robot_tab: i32,
    ab_tab: i32,
    robot_dif: i32,
    /// Виджет игрока в левом верхнем углу и последнее место мыши (нажатия идут без места).
    badge: Option<super::badge::Badge>,
    mouse: (i32, i32),
}

/// Запуск партии из меню: что запускать и пилот (имя игрока на своём сервере).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub what: LaunchKind,
    pub pilot: String,
}

/// Картинка сетки `Bm.FormMain2.2AnimMain` (1024×768) под экран `w × h`: `W × max(H, 768)`;
/// столбцы — левая полоса повтором столбцов 0…2, середина — исходные 3…1007 подряд, правая полоса повтором 1008…1019
/// (сдвиг `D = (ΔW div 2 div 3) · 3`, от ширины 1600 — ещё −249); строки — низ исходной к низу новой, верх повтором
/// трёх строк с `R = (3 − ΔH⁺ mod 3) mod 3`.
pub fn anim_main_grid(src: &mv_media::Rgba, w: i32, h: i32) -> mv_media::Rgba {
    let hd = h.max(768);
    let dh = (h - 768).max(0);
    let r = (3 - dh % 3) % 3;
    let mut d = (w - 1024) / 2 / 3 * 3;
    if w >= 1600 {
        d -= 249;
    }
    let col = |x: i32| -> i32 {
        if x < d {
            x.rem_euclid(3)
        } else if x < d + 1005 {
            x - d + 3
        } else {
            1008 + (x - d - 1005) % 12
        }
    };
    let row = |y: i32| -> i32 {
        if y >= hd - 765 + r {
            y - hd + 768
        } else {
            r + y % 3
        }
    };
    let sw = src.w as usize;
    let mut px = Vec::with_capacity((w * hd * 4) as usize);
    let cols: Vec<usize> = (0..w).map(|x| col(x).clamp(0, 1023) as usize).collect();
    for y in 0..hd {
        let sy = row(y).clamp(0, 767) as usize;
        let line = &src.px[sy * sw * 4..(sy + 1) * sw * 4];
        for &sx in &cols {
            px.extend_from_slice(&line[sx * 4..sx * 4 + 4]);
        }
    }
    mv_media::Rgba {
        w: w as u32,
        h: hd as u32,
        px,
    }
}

/// Часы — для случайного зерна.
fn clock_seed() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u32)
}

/// Вопрос перед списком «за кого продолжить» и заголовок списка.
const NO_PILOT: &str = "В этой партии нет рейнджера с вашим именем. Выбрать, за кого продолжить?";
const WHOSE: &str = "За кого продолжить?";
/// Номер списка «за кого продолжить» сохранения партии в `MainMenu::dep_win`.
const PILOT_ID: u64 = 2;
/// Номер окна ввода зерна `SEED` в `MainMenu::dep_win` (у списка зависимостей — 0).
const SEED_ID: u64 = 1;

/// Что запускает меню.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchKind {
    Sav(PathBuf),
    /// «Новая игра»: зерно галактики и выбор экрана — раса 0…4, характер 1…5, восемь уровней сложности, портрет, два
    /// навыка (0…5), два стартовых предмета (1…12), «железная воля», правила партии тонкой настройки.
    New {
        rules: Vec<u8>,
        seed: i32,
        race: u8,
        character: u8,
        background: u8,
        levels: [u8; 8],
        face: i32,
        skills: [u8; 2],
        items: [u8; 2],
        iron: bool,
    },
    /// Аркадный бой из меню: ключ арены `ABMap.map_<n>`.
    Arcade(String),
    /// «Войти»: чужой сервер `addr`; новое имя — рейнджер с выбором экрана создания.
    Join {
        addr: String,
        ranger: mv_proto::NewRanger,
    },
}

impl Launch {
    /// Для журнала: сейв или зерно новой галактики.
    pub fn describe(&self) -> String {
        match &self.what {
            LaunchKind::Sav(p) => format!("сейв {}", p.display()),
            LaunchKind::New { seed, race, .. } => format!("новая игра, зерно {seed}, раса {race}"),
            LaunchKind::Arcade(map) => format!("аркадный бой, арена {map}"),
            LaunchKind::Join { addr, .. } => format!("вход в партию {addr}"),
        }
    }
}

/// О чём окно-вопрос: «да» делает своё.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Ask {
    /// Выйти из программы (`FormMain.MsgExit`).
    #[default]
    Exit,
    /// Выйти из квеста в список (`FormGameMenu.QExit`).
    QuestExit,
    TqLeave,
    /// Удалить выбранный рекорд (`FormScore.QueryDelete`).
    ScoreDelete,
    /// Удалить свои рекорды (`FormScore.QueryClear`).
    ScoreClear,
    /// Единственная кнопка прерывает подготовку MatrixNet.
    CancelPrepare,
    /// Сообщение с одной кнопкой: ответ ничего не делает.
    Notice,
    /// Удалить выбранный сейв (`FormSaveManager.QueryDelete`).
    SaveDelete,
    /// Загрузить выбранное сохранение без модов, которых не хватает.
    SaveLacks,
    /// Включить или выключить моды по вопросу окна модов.
    Mods,
    /// Исправить порядок модов и записать; «Отмена» — просто закрыть.
    ModsOrder,
    /// Повторить запись скачанного набора или оставить прежний выбор.
    RetryMods,
    /// Нужен одноимённый мод: «ОК» — список вариантов, «Отмена» — отказ.
    ModsDep,
    /// В сохранении партии нет своего рейнджера: «ОК» — список, за кого продолжить.
    Pilot,
    /// Квест комнаты заново.
    QuestReplay,
    /// Обновиться до версии сервера: «да» — загрузка, «отмена» — нет.
    Update,
    /// Обновление установлено: после «ОК» — выход и перезапуск программы.
    UpdateRestart,
}

/// Идущий квест: свой (клиент ведёт сам) или комнаты квеста.
enum QuestRun {
    Local(Box<MenuQuest>),
    Net(Box<mv_proto::QuestScreen>),
}

#[derive(Debug, PartialEq, Eq)]
enum QuestKey {
    Exit,
    Replay,
    Answer(i32),
}

impl QuestRun {
    /// После чата сочетания с Ctrl, Shift, Alt экран квеста не обрабатывает.
    fn hotkey(&self, code: &str, mods: bool) -> Option<QuestKey> {
        if mods {
            return None;
        }
        match code {
            "Escape" => Some(QuestKey::Exit),
            "KeyR" if matches!(self, Self::Net(_)) => Some(QuestKey::Replay),
            _ => {
                let d = code.strip_prefix("Digit")?.parse().ok()?;
                super::pquest::answer_by_key(self.screen(), d).map(QuestKey::Answer)
            }
        }
    }

    fn screen(&self) -> &mv_proto::QuestScreen {
        match self {
            QuestRun::Local(q) => &q.screen,
            QuestRun::Net(s) => s,
        }
    }

    fn id(&self) -> &str {
        match self {
            QuestRun::Local(q) => &q.id,
            QuestRun::Net(s) => &s.name,
        }
    }
}

fn download_error(pending: &mut bool, state: crate::modsync::State) -> Option<String> {
    use crate::modsync::State;
    if !*pending || matches!(state, State::Busy { .. } | State::Checking) {
        return None;
    }
    *pending = false;
    match state {
        State::Failed(reason) => Some(format!("Не удалось скачать моды.\n{reason}")),
        _ => None,
    }
}

impl MainMenu {
    /// До следующего пикселя прокрутки или смены кадра корабля.
    /// В покое продолжаем опрашивать обновления и синхронизацию модов.
    pub(crate) fn next_tick(&self, now: u64) -> Option<u64> {
        if self.sub.is_some()
            || self.badge.as_ref().is_some_and(|b| b.moving())
            || self.about.is_some()
            || self.msg.is_some()
            || self.quest.is_some()
            || self.robot_running()
            || self.frozen.is_some()
        {
            return None;
        }
        let live = super::settings::live();
        let mut wait = 100;
        if live.anim_main_fon {
            wait = self.scroll.next.saturating_sub(now);
        }
        if live.anim_menu_ship {
            for s in &self.ships {
                let next: u64 = s.reels[s.cur]
                    .order
                    .iter()
                    .take(s.next)
                    .map(|o| u64::from(o.1.max(1)))
                    .sum();
                wait = wait.min((s.t0 + next).saturating_sub(now));
            }
        }
        Some(wait)
    }

    /// Открытие меню: версия, логотипы на первом кадре, ролики корабля; `seed` — генератор интерфейса.
    pub fn open(form: &mut Form, res: &mut Res, seed: u64, cnt: &Counters) -> Self {
        form.set_text("LoadRobotCnt", &format!("{}/{}", cnt.robot.0, cnt.robot.1));
        form.set_text("LoadQuestCnt", &format!("{}/{}", cnt.quest.0, cnt.quest.1));
        form.set_text("LoadABCnt", &cnt.ab.to_string());
        form.set_text("ModsCnt", &cnt.mods.to_string());
        let key = if form.size.0 >= 1280 {
            "FormMain.Version"
        } else {
            "FormMain.Version2"
        };
        let mut v = build::lang(&res.cfg, key)
            .unwrap_or_default()
            .replace("<Value>", GAME_VERSION);
        // Номер комплекта — чтобы игрок мог назвать свою версию.
        if let Some(own) = crate::selfupdate::local_version() {
            v = format!("Multiverse {own}. {v}");
        }
        form.set_text("LVersion", &v);
        let version = v;
        for n in ["LogoElemental", "Logo1C"] {
            if let Some(id) = form.find(n) {
                form.nodes[id].p.insert("Stop".into(), "True".into());
            }
        }
        // Корабли рисует код: элемент — буфер, картинку ставит ролик. Гаалы — только если раскладка включила их
        // элемент; сначала выбирается ролик дополнения, затем гаалов из того же генератора.
        let gaal_on = form
            .find("AnimGaalShip")
            .is_some_and(|id| form.nodes[id].active);
        let mut ships = Vec::new();
        for (node, first, anim) in [
            (
                "AnimAddonShip",
                "Bm.FormMain3.2Ship{n}",
                "Bm.FormMain3.2ShipA{n}",
            ),
            (
                "AnimGaalShip",
                "Bm.FormMain3.AnimGaalShip0{n}",
                "Bm.FormMain3.AnimGaalShip0{n}A",
            ),
        ] {
            if node == "AnimGaalShip" && !gaal_on {
                continue;
            }
            let reels: Vec<Reel> = (1..=3)
                .filter_map(|n| {
                    let k = |s: &str| s.replace("{n}", &n.to_string());
                    Reel::load(res, &k(first), &k(anim))
                })
                .collect();
            if reels.len() != 3 {
                eprintln!(
                    "главное меню: у {node} ролики не собрались ({} из 3)",
                    reels.len()
                );
                continue;
            }
            let start = reels[0].start.clone();
            ships.push(Ship {
                node,
                reels,
                cur: 0,
                prev: None,
                buf: start,
                next: 0,
                t0: 0,
                tex: None,
                fresh: true,
            });
            if let Some(id) = form.find(node) {
                form.nodes[id].kind = Kind::GraphBuf;
            }
        }
        add_join(form, res);
        // Сетка-накладка `AnimMain` при экране не 1024×768 — картинка под экран по столбцам и строкам, а не
        // растянутая.
        let grid = form.find("AnimMain").and_then(|id| {
            let (w, h) = form.size;
            if w <= 1024 && h <= 768 {
                return None;
            }
            let key = crate::forms::layout::key_of(form.nodes[id].param("Image")?).to_string();
            let src = res.rgba(&key)?;
            (src.w == 1024 && src.h == 768).then(|| {
                let mut grid = anim_main_grid(&src, w, h);
                mv_media::gi::repack(&mut grid);
                grid
            })
        });
        Self {
            ships,
            ship_rng: seed | 1,
            grid,
            scroll: Scroll::default(),
            msg: None,
            refusal: None,
            dep_win: None,
            whose: None,
            typing: Default::default(),
            seed: None,
            sub: None,
            restart: false,
            version_shown: version.clone(),
            download_all: false,
            version,
            frozen: None,
            gray_bg: None,
            bg_mono: false,
            strip: MenuStrip::initial(res, form.size, seed as u32),
            sounds: Vec::new(),
            quit: false,
            lq: None,
            quest_tab: 0,
            started: None,
            quest: None,
            quest_bars: Default::default(),
            ask: Ask::Exit,
            quest_end: None,
            quest_left: false,
            about: None,
            about_score: false,
            ach: None,
            score: None,
            battle: None,
            mp: None,
            launcher: None,
            arena: None,
            arena_go: None,
            tq: None,
            chat: Default::default(),
            chat_tex: None,
            chat_px: (0, 0),
            chat_mouse: (0, 0),
            chat_room: false,
            newgame: None,
            ctrl: false,
            shift: false,
            save: None,
            settings: None,
            mods: None,
            game: None,
            launch: None,
            robot_tab: 0,
            ab_tab: 0,
            robot_dif: 1,
            robot: None,
            party: None,
            join_prefill: None,
            badge: Some(super::badge::Badge::open(res)),
            mouse: (0, 0),
        }
    }

    /// Меню — заново под размер окна `size`: раскладка экрана делается один раз, при построении, а
    /// место «ВОЙТИ» и сдвинутых под ним кнопок ставит открытие. Сообщение поверх остаётся, по центру нового окна.
    pub(crate) fn resized(
        &mut self,
        form: &mut Form,
        res: &mut Res,
        gfx: &mut Gfx,
        size: (i32, i32),
    ) {
        let Some(mut f) = build::build(&res.cfg, "MainForm") else {
            return;
        };
        let r = &*res;
        f.layout(size.0, size.1, &|k| r.frame(k));
        f.set_active("PanelLoad", false);
        let cnt = (self.game.as_ref())
            .map(|(dir, _)| load_counters(&res.cfg.lang, dir))
            .unwrap_or_default();
        let new = Self::open(&mut f, res, self.ship_rng, &cnt);
        res.preload(&f);
        let grid = form.find("AnimMain").and_then(|id| form.nodes[id].buf);
        for tex in (self.ships.iter().filter_map(|s| s.tex)).chain(grid.map(|b| b.0)) {
            gfx.free(tex);
        }
        self.ships = new.ships;
        self.grid = new.grid;
        self.strip = new.strip;
        self.version = new.version;
        self.version_shown = new.version_shown;
        if let Some(m) = self.msg.as_mut() {
            m.fit_screen(res, size);
        }
        *form = f;
    }

    /// Виджет игрока виден: корень меню (без раздела, квеста и «Об авторах»); окно «Присоединиться» и вопрос — поверх.
    fn badge_live(&self) -> bool {
        self.sub.is_none() && self.quest.is_none() && self.about.is_none()
    }

    /// Идущий квест — для музыки и звуков его событий.
    pub(crate) fn quest_screen(&self) -> Option<&mv_proto::QuestScreen> {
        self.quest.as_ref().map(|(q, _)| q.screen())
    }

    /// Открыт корень меню, без раздела, квеста и «Об авторах».
    pub(crate) fn at_root(&self) -> bool {
        self.badge_live()
    }

    /// Виджет игрока забирает мышь и клавиатуру: на корне меню без окна поверх.
    fn badge_input(&self) -> bool {
        self.badge_live() && self.msg.is_none()
    }

    /// Состояние виджета игрока (журнал шагов без рук).
    pub fn badge_state(&self) -> Option<String> {
        self.badge
            .as_ref()
            .filter(|_| self.badge_live())
            .map(|b| format!("виджет: {}", b.state()))
    }

    /// Планетарный бой идёт (музыку меню — выключить).
    pub fn robot_running(&self) -> bool {
        self.robot.is_some()
            || self.mp.as_ref().is_some_and(Multiplayer::battle_running)
            || self
                .launcher
                .as_ref()
                .is_some_and(crate::matrixnet::launcher::Run::battle)
    }

    /// При подготовке работает кнопка отмены. У открытого лаунчера свой ввод.
    fn launcher_blocks_input(&self) -> bool {
        self.launcher.is_some() && (self.ask != Ask::CancelPrepare || self.msg.is_none())
    }

    fn launcher_poll(&mut self, form: &mut Form, res: &mut Res) {
        let Some(l) = self.launcher.as_mut() else {
            return;
        };
        let state = l.poll();
        if self.ask == Ask::CancelPrepare && (!l.preparing() || state.is_err()) {
            self.msg = None;
            self.ask = Ask::default();
        }
        match state {
            Ok(true) => {}
            Ok(false) => {
                self.launcher = None;
                crate::matrixnet::launcher::focus_host();
            }
            Err(e) => {
                self.launcher = None;
                self.notice_error(form, res, &e);
            }
        }
    }

    /// «Мультиплеер» планетарных боёв: лаунчер MatrixNet поверх окна игры.
    fn open_launcher(&mut self, form: &mut Form, res: &mut Res) {
        if self.launcher.is_some() {
            return;
        }
        let game = self.game.as_ref().map(|(p, _)| p.clone());
        let name = crate::profile::get().name;
        match crate::matrixnet::launcher::Run::start(game.as_deref(), &name) {
            Ok(r) => {
                if r.preparing() {
                    self.msg = MsgBox::open(
                        res,
                        form.size,
                        "Готовлю планетарные бои из данных вашей игры. Обычно это меньше минуты.\n\nОкно можно закрыть: \
                         подготовка не прервётся.",
                        Icon::Info,
                        false,
                        false,
                    );
                    self.ask = Ask::CancelPrepare;
                }
                self.launcher = Some(r);
            }
            Err(e) => self.notice_error(form, res, &e),
        }
    }

    /// Бой кончился: победа у карты блока `RobotsMap` — отметка; экран боёв — заново; нет файла итога — сообщение.
    fn robot_poll(&mut self, form: &mut Form, res: &mut Res) {
        let Some(o) = self.robot.as_mut().and_then(|b| b.poll()) else {
            return;
        };
        let b = self.robot.take();
        println!("планетарный бой: итог {:?}, время {}", o.code, o.time);
        if o.code == Some(3)
            && let Some(b) = &b
            && let Some(n) = b.number
            && let Err(e) = super::robot_battle::save_win(n, b.dif, o.time)
        {
            eprintln!("robotcomplate.dat: {e}");
        }
        if self.battle.as_ref().is_some_and(|b| b.mode == Mode::Robot) {
            self.close_sub(form);
            self.press(form, res, "LoadRobot", 0);
        }
        if o.code.is_none() {
            let t = "Планетарный бой завершился без итога (процесс боя упал).";
            self.msg = MsgBox::open(res, form.size, t, Icon::Error, false, true);
            if self.msg.is_some() {
                self.ask = Ask::Notice;
            }
        }
    }

    /// Буфер снимка для `BackgroundGrayscale`. Снимок делается один раз на открытие и размер.
    fn cache_background(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>, frame: u64, mono: bool) {
        let (w, h) = gfx.size();
        let size = (w as u32, h as u32);
        if self
            .gray_bg
            .is_none_or(|(at, used, _)| at != frame || used != size || self.bg_mono != mono)
        {
            let mut cached = self.gray_bg.map(|(_, _, tex)| tex);
            let Some((tex, _)) = gfx.snapshot(out, &mut cached, mono) else {
                return;
            };
            self.bg_mono = mono;
            self.gray_bg = Some((frame, size, tex));
        }
        if let Some((_, _, tex)) = self.gray_bg {
            out.clear();
            out.push(Draw {
                tex,
                pipe: Pipe::Sprite,
                inst: Inst {
                    center: [w / 2.0, h / 2.0],
                    half: [w / 2.0, h / 2.0],
                    rot: 0.0,
                    color: [1.0; 4],
                    extra: [0.0; 4],
                    uv: [0.0, 0.0, 1.0, 1.0],
                },
            });
        }
    }

    // У менеджера модов подложка затемнена и до, и после закрытия
    // предупреждения о модах.
    fn needs_snapshot(&self) -> bool {
        self.sub.is_some()
            && (self.save.is_some()
                || self.settings.is_some()
                || self.ach.is_some()
                || self.mods.is_some()
                || self.battle.is_some()
                || self.arena.is_some()
                || self.tq.is_some()
                || self.party.is_some()
                || self.lq.is_some())
    }

    /// Кадр: фон, корабль, меню; поверх — раздел и окно-вопрос.
    pub fn draw(&mut self, form: &mut Form, res: &mut Res, gfx: &mut Gfx, now: u64) -> Vec<Draw> {
        self.robot_poll(form, res);
        self.launcher_poll(form, res);
        self.mod_sync(form, res);
        if self.download_all
            && self.msg.is_none()
            && self.dep_win.is_none()
            && let Some(reason) = download_error(&mut self.download_all, crate::modsync::state())
        {
            self.notice_error(form, res, &reason);
        }
        self.self_update(res, form.size);
        let t = self.frozen.unwrap_or(now);
        let live = super::settings::live();
        let s = if live.anim_main_fon {
            self.scroll.tick(t)
        } else {
            1
        };
        form.move_to("ImageFon1", -s, 0);
        form.move_to("ImageFon2", FON_W as i32 - s, 0);
        if let Some(im) = self.grid.take()
            && let Some(id) = form.find("AnimMain")
        {
            let tex = gfx.upload(&im);
            form.nodes[id].kind = Kind::GraphBuf;
            form.nodes[id].buf = Some((tex, (im.w, im.h)));
        }
        for ship in &mut self.ships {
            let fresh = std::mem::take(&mut ship.fresh);
            if fresh {
                ship.prev = None;
                if live.anim_menu_ship {
                    ship.begin(t, &mut self.ship_rng);
                } else {
                    ship.buf.clone_from(&ship.reels[0].start);
                }
            }
            if (live.anim_menu_ship && ship.step(t, &mut self.ship_rng))
                || fresh
                || ship.tex.is_none()
            {
                let tex = match ship.tex {
                    Some(old) => gfx.update(old, &ship.buf),
                    None => gfx.upload(&ship.buf),
                };
                ship.tex = Some(tex);
                form.set_buf(ship.node, tex, (ship.buf.w, ship.buf.h));
            }
        }
        // Комната квеста: события связи — и под экраном квеста (он её же).
        let tq_outs = match (self.sub.as_mut(), self.tq.as_mut()) {
            (Some(f), Some(t)) => {
                let o = t.tick(f, res, now);
                t.upload(f, res, gfx);
                o
            }
            _ => vec![],
        };
        self.chat_lines();
        for o in tq_outs {
            self.tq_out(form, res, o);
        }
        // Лобби «ВОЙТИ»: список партий и ответ хоста на вход.
        let party_out = match (self.sub.as_mut(), self.party.as_mut()) {
            (Some(f), Some(p)) => {
                let o = p.tick(f, res, now);
                p.upload(f, gfx);
                o
            }
            _ => None,
        };
        if let Some(o) = party_out {
            self.party_out(form, res, o);
        }
        // В большом окне за кромкой картинки квеста виден прежний экран списка.
        // Не вызываем под ним обработчики разделов и не меняем состояние выбора.
        let mut out = Vec::new();
        if self.quest.is_none() || form.size.0 > 1920 || form.size.1 > 1200 {
            self.strip.draw(res, gfx, &mut out, self.lq.is_some());
            out.extend(form.draw(res, gfx, t));
            let settings = super::settings::live();
            let snapshot = self.needs_snapshot();
            if snapshot && settings.bg_gray {
                self.cache_background(gfx, &mut out, t, true);
            } else if !(snapshot && settings.bg_shade && self.frozen.is_some())
                && let Some((_, _, tex)) = self.gray_bg.take()
            {
                gfx.free(tex);
            }
            if snapshot && settings.bg_shade {
                let (w, h) = gfx.size();
                out.push(Draw {
                    tex: gfx.white,
                    pipe: Pipe::Sprite,
                    inst: Inst {
                        center: [w / 2.0, h / 2.0],
                        half: [w / 2.0, h / 2.0],
                        rot: 0.0,
                        color: [0.0, 0.0, 0.0, 0.5],
                        extra: [0.0; 4],
                        uv: [0.0, 0.0, 1.0, 1.0],
                    },
                });
            }
            // Затемнение поверх замороженного меню меняется только при
            // переключении настройки или размера. Храним результат смешивания.
            if snapshot
                && settings.bg_shade
                && !settings.bg_gray
                && self.frozen.is_some()
                && res.settled()
            {
                self.cache_background(gfx, &mut out, t, false);
            }
        }
        if let Some((_, qf)) = self.quest.as_mut() {
            if !out.is_empty() {
                if let Some(f) = self.sub.as_mut() {
                    out.extend(f.draw(res, gfx, t));
                }
                if let Some(id) = qf.find("BGImage") {
                    // В игре с планеты подложка по-прежнему закрывает весь экран.
                    qf.nodes[id].p.remove("MvQuestBg");
                }
            }
            if let Some(t) = &mut self.tq {
                t.voters.upload(qf, res, gfx);
            }
            super::pquest::bars_tick(qf, &mut self.quest_bars, now);
            super::pquest::button_help(qf, &res.cfg);
            out.extend(qf.draw(res, gfx, now));
            self.sounds.extend(take_sounds(qf));
            self.draw_chat(res, gfx, &mut out);
            if let Some(m) = self.msg.as_mut() {
                out.extend(m.form.draw(res, gfx, now));
                self.sounds.extend(take_sounds(&mut m.form));
            }
            return out;
        }
        let mut mp_out = None;
        let mut arena_out = None;
        if let Some(f) = self.sub.as_mut() {
            if let Some(a) = self.arena.as_mut() {
                arena_out = a.tick(f, res, now);
                a.upload(f, res, gfx);
                if let Some(go) = a.take_fight() {
                    self.arena_go = Some(go);
                }
            }
            if let Some(m) = self.mp.as_mut() {
                mp_out = m.tick(f, res, now);
                if mp_out.is_none() {
                    mp_out = m.take_notice().map(multiplayer::Out::Notice);
                }
                m.upload(f, gfx);
            }
            if let Some(q) = self.lq.as_mut() {
                q.upload(f, gfx);
            }
            if let Some(a) = self.about.as_mut() {
                a.tick(f, now);
            }
            if let Some(b) = self.battle.as_mut() {
                b.upload(f, gfx);
            }
            if let Some(g) = self.newgame.as_mut() {
                g.tick(f, now);
                g.help(f, res);
            }
            if self.msg.is_none()
                && self.dep_win.is_none()
                && let Some(m) = self.mods.as_mut()
            {
                m.tick(f, now);
            }
            if let Some(s) = self.save.as_mut() {
                s.upload(f, gfx);
            }
            if let Some(s) = self.settings.as_mut() {
                s.help(f);
                s.sb_tick(f, now);
            }
            if let Some(a) = self.ach.as_mut() {
                a.sb_tick(f, now);
            }
            if let Some(b) = self.battle.as_mut() {
                b.sb_tick(f, now);
            }
            if let Some(q) = self.lq.as_mut() {
                q.sb_tick(f, now);
            }
            if let Some(s) = self.save.as_mut() {
                s.leave_tick(f, res, crate::leaving::coming(), save_load::save_dir());
                s.sb_tick(f, now);
            }
            out.extend(f.draw(res, gfx, now));
            self.sounds.extend(take_sounds(f));
            // У списка квестов виден уже затемнённый фон. Сохраняем один раз
            // и подставляем после закрытия, иначе полоса темнела бы каждый кадр.
            if self.lq.is_some()
                && form.size.1 > FON_H
                && self.strip.list.is_none()
                && self.strip.source.is_none()
                && res.settled()
            {
                self.strip.list = MenuStrip::capture(gfx, &out);
            }
        }
        if self.badge_live()
            && let Some(b) = self.badge.as_mut()
        {
            b.draw(res, gfx, std::time::Instant::now(), &mut out);
        }
        if let Some(m) = self.msg.as_mut() {
            out.extend(m.form.draw(res, gfx, now));
            self.sounds.extend(take_sounds(&mut m.form));
        }
        if let Some(w) = self.dep_win.as_mut() {
            w.tick(now);
            out.extend(w.form().draw(res, gfx, now));
        }
        if let Some(o) = mp_out {
            self.mp_out(form, res, Some(o));
        }
        if let Some(o) = arena_out {
            self.arena_out(form, res, o);
        }
        out
    }

    /// Экран квеста комнаты открыт — на нём чат комнаты.
    fn chat_shown(&self) -> bool {
        matches!(self.quest, Some((QuestRun::Net(_), _)))
    }

    /// Новые строки чата комнаты квеста; вышел из неё — чат пуст.
    fn chat_lines(&mut self) {
        let room = self.tq.as_ref().is_some_and(|t| t.room().is_some());
        if self.chat_room != room {
            self.chat_room = room;
            self.chat.reset_room();
        }
        if let Some(t) = self.tq.as_mut().filter(|_| room) {
            for l in t.take_lines() {
                self.chat.push(l);
            }
        }
    }

    /// Чат комнаты квеста: кнопка и окно в левом нижнем углу, как чат партии в игре.
    fn draw_chat(&mut self, res: &Res, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        if !self.chat_shown() {
            return;
        }
        self.chat.load(&|p: &str| res.read_path(p));
        self.chat.quest(true);
        self.chat.no_items = true;
        let (sw, sh) = gfx.size();
        self.chat_px = (sw as i32, sh as i32);
        let now = std::time::Instant::now();
        let Some((im, x, y, changed)) = self.chat.image(sw as i32, sh as i32, now) else {
            self.chat.shown = false;
            return;
        };
        self.chat.shown = true;
        let tex = match self.chat_tex {
            Some(t) if changed => gfx.update(t, &im),
            Some(t) => t,
            None => gfx.upload(&im),
        };
        self.chat_tex = Some(tex);
        let (w, h) = gfx.tex_size(tex);
        out.push(Draw {
            tex,
            pipe: Pipe::Sprite,
            inst: Inst {
                center: [x as f32 + w / 2.0, y as f32 + h / 2.0],
                half: [w / 2.0, h / 2.0],
                rot: 0.0,
                color: [1.0; 4],
                extra: [0.0; 4],
                uv: [0.0, 0.0, 1.0, 1.0],
            },
        });
    }

    /// Нажатие на чат экрана квеста: `true` — съедено.
    fn chat_down(&mut self) -> bool {
        let (g, (x, y)) = (self.chat_geom(), self.chat_mouse);
        self.chat_shown() && self.chat.mouse_down(&g, x, y)
    }

    fn chat_geom(&self) -> super::chat::Geom {
        self.chat.geom(self.chat_px.0, self.chat_px.1)
    }

    fn chat_act(&self, a: Option<super::chat::Act>) {
        if let (Some(super::chat::Act::Send(text, _)), Some(t)) = (a, self.tq.as_ref()) {
            t.say(text);
        }
    }

    /// Клавиша чату на экране квеста: `true` — съедена.
    fn chat_key(&mut self, code: &str, text: &str) -> bool {
        use winit::keyboard::{Key, NamedKey};
        if !self.chat_shown() {
            return false;
        }
        let k = match code {
            "Enter" | "NumpadEnter" => Key::Named(NamedKey::Enter),
            "Escape" => Key::Named(NamedKey::Escape),
            "Backspace" => Key::Named(NamedKey::Backspace),
            "Delete" => Key::Named(NamedKey::Delete),
            "ArrowLeft" => Key::Named(NamedKey::ArrowLeft),
            "ArrowRight" => Key::Named(NamedKey::ArrowRight),
            "Home" => Key::Named(NamedKey::Home),
            "End" => Key::Named(NamedKey::End),
            "Space" => Key::Named(NamedKey::Space),
            _ => Key::Character(text.into()),
        };
        let Some(act) = self.chat.key_mods(&k, self.ctrl, self.shift) else {
            return false;
        };
        self.chat_act(act);
        true
    }

    /// Меню перезапущено на модах партии: лобби, вход в неё продолжится сам ([`super::party_lobby::rejoin`]).
    pub fn open_rejoin(&mut self, form: &mut Form, res: &mut Res) {
        self.open_party(form, res, 0);
    }

    /// Лобби «ВОЙТИ»: форма `LoadQuest` заново.
    fn open_party(&mut self, form: &mut Form, res: &mut Res, now: u64) {
        self.close_sub(form);
        if crate::modsync::follow(settings::server(), true) {
            self.restart = true;
            return;
        }
        let Some(mut f) = build::build(&res.cfg, "LoadQuest") else {
            return;
        };
        let r = &*res;
        f.layout(form.size.0, form.size.1, &|k| r.frame(k));
        f.set_active("PanelLoad", false);
        let p = super::party_lobby::PartyLobby::open(
            &mut f,
            res,
            self.game.as_ref().map(|g| g.0.as_path()),
        );
        res.preload(&f);
        self.sub = Some(f);
        self.party = Some(p);
        self.frozen = Some(now);
        form.drop_hover();
    }

    /// Итог лобби «ВОЙТИ»: назад; свой рейнджер у хоста — вход сразу; нет — экран создания в режиме входа.
    fn party_out(&mut self, form: &mut Form, res: &mut Res, o: super::party_lobby::Out) {
        use super::party_lobby::Out;
        match o {
            Out::Mods => {
                self.close_sub(form);
                self.press(form, res, "Mods", 0);
            }
            Out::UseMods(mods) => {
                if let Err(e) = crate::modsync::use_set(&mods) {
                    self.notice_error(form, res, &e);
                    return;
                }
                println!("лобби партий: включён набор партии, модов {}", mods.len());
                self.close_sub(form);
                self.restart = true;
            }
            Out::Fresh => self.apply_download(form, res, false),
            Out::Back => self.close_sub(form),
            Out::Direct { addr, name } => {
                self.close_sub(form);
                new_game::save_join(&addr, &name);
                println!("вход из меню: {addr}, свой рейнджер «{name}»");
                self.launch = Some(Launch {
                    what: LaunchKind::Join {
                        addr,
                        ranger: mv_proto::NewRanger::default(),
                    },
                    pilot: name,
                });
            }
            Out::Create { addr, name } => {
                self.close_sub(form);
                self.join_prefill = Some((addr, name));
                self.press(form, res, "MvJoinCreate", 0);
            }
        }
    }

    pub fn mouse_move(&mut self, form: &mut Form, x: i32, y: i32) {
        self.mouse = (x, y);
        if self.launcher_blocks_input() {
            return;
        }
        if let Some(w) = self.dep_win.as_mut() {
            w.mouse_move(x, y);
        } else if let Some(m) = self.msg.as_mut() {
            m.mouse_move(x, y);
        } else if self.quest.is_some() {
            // Над чатом экран квеста мышь не видит.
            let g = self.chat_geom();
            self.chat_mouse = (x, y);
            let over = self.chat_shown() && self.chat.hover(&g, x, y);
            let (x, y) = if over { (-10_000, -10_000) } else { (x, y) };
            if let Some((_, qf)) = self.quest.as_mut() {
                qf.mouse_move(x, y);
                super::pquest::hover(qf);
            }
        } else if let Some(f) = self.sub.as_mut() {
            f.mouse_move(x, y);
            if let Some(m) = self.mp.as_mut() {
                m.mouse_move(f, x, y);
            }
            if let Some(a) = self.arena.as_mut() {
                a.mouse_move(f, x, y);
            }
            if let Some(t) = self.tq.as_mut() {
                t.mouse_move(f, x, y);
            }
            if let Some(p) = self.party.as_mut() {
                p.mouse_move(f, x, y);
            }
            if let Some(q) = self.lq.as_mut() {
                q.mouse_move(f, x, y);
            }
            if let Some(s) = self.score.as_mut() {
                s.mouse_move(f, x, y);
            }
            if let Some(b) = self.battle.as_mut() {
                b.mouse_move(f, x, y);
            }
            if let Some(s) = self.save.as_mut() {
                s.mouse_move(f, x, y);
            }
            if let Some(s) = self.settings.as_mut() {
                s.mouse_move(f, x, y);
            }
            if let Some(m) = self.mods.as_mut() {
                m.mouse_move(f, x, y);
            }
            if let Some(g) = self.newgame.as_mut() {
                g.mouse_move(f, x, y);
            }
        } else if self.badge_input() && self.badge.as_mut().is_some_and(|b| b.mouse_move(x, y)) {
            // Под виджетом (и под окном выбора портрета) меню мышь не видит.
            form.mouse_move(-10_000, -10_000);
        } else {
            form.mouse_move(x, y);
        }
    }

    pub fn wheel(&mut self, lines: i32) {
        if self.launcher_blocks_input() {
            return;
        }
        if let Some(w) = self.dep_win.as_mut() {
            w.wheel(lines);
            return;
        }
        if let Some(m) = self.msg.as_mut() {
            m.wheel(lines);
            return;
        }
        if self.quest.is_some() && self.chat_shown() {
            let (g, (x, y)) = (self.chat_geom(), self.chat_mouse);
            if self.chat.wheel(&g, x, y, lines as f32) {
                return;
            }
        }
        if let Some((_, qf)) = self.quest.as_mut() {
            super::pquest::wheel(qf, lines);
            return;
        }
        if let (Some(f), Some(a)) = (self.sub.as_mut(), self.arena.as_mut()) {
            a.wheel(f, lines);
            return;
        }
        if let (Some(f), Some(t)) = (self.sub.as_mut(), self.tq.as_mut()) {
            t.wheel(f, lines);
            return;
        }
        if let (Some(f), Some(p)) = (self.sub.as_mut(), self.party.as_mut()) {
            p.wheel(f, lines);
            return;
        }
        if let (Some(f), Some(m)) = (self.sub.as_mut(), self.mp.as_mut()) {
            m.wheel(f, lines);
        }
        if let (Some(f), Some(q)) = (self.sub.as_mut(), self.lq.as_mut()) {
            q.wheel(f, lines);
        }
        if let (Some(f), Some(a)) = (self.sub.as_mut(), self.ach.as_mut()) {
            a.wheel(f, lines);
        }
        if let (Some(f), Some(b)) = (self.sub.as_mut(), self.battle.as_mut()) {
            b.wheel(f, lines);
        }
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.save.as_mut()) {
            s.wheel(f, lines);
        }
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.settings.as_mut()) {
            s.wheel(f, lines);
        }
        if let (Some(f), Some(m)) = (self.sub.as_mut(), self.mods.as_mut()) {
            m.wheel(f, lines);
        }
        if let (Some(f), Some(g)) = (self.sub.as_mut(), self.newgame.as_mut()) {
            g.wheel(f, lines);
        }
    }

    /// Окно «Загрузить» открыто и превью не показано — петля помех.
    pub fn save_loop(&self) -> bool {
        self.sub.is_some() && self.save.as_ref().is_some_and(|s| s.looping())
    }

    /// Нажатие: полосы прокрутки, строки списков и залипающие кнопки срабатывают сразу, обычные
    /// кнопки — на отпускании.
    pub fn mouse_down(&mut self, form: &mut Form, res: &mut Res) {
        if self.launcher_blocks_input() {
            return;
        }
        if let Some(w) = self.dep_win.as_mut() {
            w.mouse_down();
        } else if let Some(m) = self.msg.as_mut() {
            m.mouse_down();
        } else if self.quest.is_some() && self.chat_down() {
        } else if let Some((_, qf)) = self.quest.as_mut() {
            qf.mouse_down();
            if !super::pquest::bars_down(qf, &mut self.quest_bars) {
                super::pquest::style_down(qf);
            }
        } else if let Some(f) = self.sub.as_mut() {
            f.mouse_down();
            if let Some(m) = self.mp.as_mut() {
                m.mouse_down(f, res);
                return;
            }
            if let Some(a) = self.arena.as_mut() {
                a.mouse_down(f, res);
                return;
            }
            if let Some(t) = self.tq.as_mut() {
                t.mouse_down(f, res);
                return;
            }
            if let Some(p) = self.party.as_mut() {
                p.mouse_down(f, res);
                return;
            }
            // Полосы прокрутки списков и описаний.
            let mut bar = false;
            if let Some(a) = self.ach.as_mut() {
                bar |= a.mouse_down(f);
            }
            if let Some(b) = self.battle.as_mut() {
                bar |= b.mouse_down(f);
            }
            if let Some(q) = self.lq.as_mut() {
                bar |= q.mouse_down(f);
            }
            if let Some(s) = self.save.as_mut() {
                bar |= s.mouse_down(f);
            }
            // Залипающие кнопки и стрелки портрета «новой игры» действуют на нажатие.
            let fix = f.hover.filter(|&h| f.acts_on_press(h));
            if !bar && f.hover.is_none() {
                // Строка списка — выбор сразу.
                if let Some(b) = self.battle.as_mut() {
                    b.row_down(f, res);
                }
                if let Some(q) = self.lq.as_mut() {
                    let (x, y) = f.mouse;
                    q.click_row(f, res, x, y);
                }
                if let Some(s) = self.save.as_mut() {
                    s.row_down(f);
                }
                if let Some(s) = self.score.as_mut() {
                    s.row_down(f, res);
                }
            }
            if let Some(h) = fix.filter(|_| !bar) {
                if let Some(b) = self.battle.as_mut() {
                    b.fix_down(f, res);
                }
                if let Some(q) = self.lq.as_mut() {
                    q.sync_tabs(f, res);
                    let own = format!("ButGroup{}", q.tab);
                    if let Some(id) = f.find(&own) {
                        f.nodes[id].btn.down = true;
                    }
                }
                // Вкладки открытой тонкой настройки — её дело (ниже, `mouse_down` панели).
                if let Some(g) = self.newgame.as_mut().filter(|g| !g.rules.shown) {
                    g.ctrl_shift = self.ctrl && self.shift;
                    let name = f.nodes[h].name.clone();
                    let out = g.press(f, res, &name);
                    self.newgame_out(form, res, out);
                    return;
                }
            }
            let Some(f) = self.sub.as_mut() else { return };
            if let Some(g) = self.newgame.as_mut() {
                g.mouse_down(f);
            }
            if let Some(s) = self.settings.as_mut() {
                s.mouse_down(f);
            }
            if let Some(m) = self.mods.as_mut() {
                m.mouse_down(f);
            }
        } else {
            let (x, y) = self.mouse;
            let input = self.badge_input();
            if !(input && self.badge.as_mut().is_some_and(|b| b.mouse_down(x, y))) {
                form.mouse_down();
            }
        }
    }

    /// Окно программы потеряло фокус: ползунок настроек, взятый мышью, отпущен.
    pub fn release_mouse(&mut self) {
        if let Some(s) = self.settings.as_mut() {
            s.release();
        }
    }

    /// Отпускание: щелчок по кнопке — действие.
    pub fn mouse_up(&mut self, form: &mut Form, res: &mut Res, now: u64) {
        if self.launcher_blocks_input() {
            return;
        }
        if let Some(w) = self.dep_win.as_mut() {
            if let Some(a) = w.mouse_up() {
                self.dep_answer(form, res, a);
            }
            return;
        }
        if let Some(m) = self.msg.as_mut() {
            if let Some(a) = m.mouse_up() {
                self.answer(form, res, a);
            }
            return;
        }
        if self.chat_shown() {
            let (g, (x, y)) = (self.chat_geom(), self.chat_mouse);
            let (taken, act) = self.chat.mouse_up(&g, x, y);
            self.chat_act(act);
            if taken {
                return;
            }
        }
        if let Some((_, qf)) = self.quest.as_mut() {
            if super::pquest::bars_up(&mut self.quest_bars) {
                qf.mouse_up();
                take_clicks(qf);
                return;
            }
            let id = super::pquest::answer_at(qf);
            qf.mouse_up();
            let clicks = take_clicks(qf);
            if clicks.iter().any(|c| c == "ButtonExit") {
                self.ask_quest_exit(res);
            } else if let Some(id) = id {
                self.quest_answer(form, res, id);
            }
            return;
        }
        if let (Some(f), Some(m)) = (self.sub.as_mut(), self.mp.as_mut()) {
            let out = m.mouse_up(f, res);
            self.mp_out(form, res, out);
            return;
        }
        if let (Some(f), Some(a)) = (self.sub.as_mut(), self.arena.as_mut()) {
            if let Some(o) = a.mouse_up(f, res) {
                self.arena_out(form, res, o);
            }
            return;
        }
        if let (Some(f), Some(t)) = (self.sub.as_mut(), self.tq.as_mut()) {
            if let Some(o) = t.mouse_up(f, res) {
                self.tq_out(form, res, o);
            }
            return;
        }
        if let (Some(f), Some(p)) = (self.sub.as_mut(), self.party.as_mut()) {
            if let Some(o) = p.mouse_up(f, res) {
                self.party_out(form, res, o);
            }
            return;
        }
        // Была нажата полоса прокрутки — отпускание только ей.
        let bar = self.ach.as_mut().is_some_and(|a| a.sb_up())
            | self.battle.as_mut().is_some_and(|b| b.sb_up())
            | self.lq.as_mut().is_some_and(|q| q.sb_up())
            | self.save.as_mut().is_some_and(|s| s.sb_up());
        if bar {
            if let Some(f) = self.sub.as_mut() {
                f.mouse_up();
                take_clicks(f);
            }
            return;
        }
        // «Об авторах»: отпускание кнопки мыши в любом месте — в меню.
        if self.about.is_some() {
            self.about_exit(form, res);
            return;
        }
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.score.as_mut()) {
            f.mouse_up();
            let clicks = take_clicks(f);
            let out = s.click(f, res, &clicks);
            self.score_out(form, res, out);
            return;
        }
        if let (Some(f), Some(b)) = (self.sub.as_mut(), self.battle.as_mut()) {
            f.mouse_up();
            let clicks = take_clicks(f);
            let out = b.mouse_up(f, res, &clicks);
            self.battle_out(form, res, out);
            return;
        }
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.save.as_mut()) {
            f.mouse_up();
            let clicks = take_clicks(f);
            let out = s.mouse_up(f, &clicks);
            self.save_out(form, res, out);
            return;
        }
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.settings.as_mut()) {
            f.mouse_up();
            let clicks = take_clicks(f);
            let out = s.mouse_up(f, &clicks);
            self.settings_out(form, res, out);
            return;
        }
        if let (Some(f), Some(m)) = (self.sub.as_mut(), self.mods.as_mut()) {
            f.mouse_up();
            let clicks = take_clicks(f);
            let out = m.mouse_up(f, &clicks);
            self.mods_out(form, res, out);
            return;
        }
        // «Новая игра»: обычная кнопка — при отпускании над собой (залипающие сработали при нажатии).
        if let (Some(f), Some(g)) = (self.sub.as_mut(), self.newgame.as_mut()) {
            let (hover, pressed) = (f.hover, f.pressed);
            g.mouse_up(f);
            f.mouse_up();
            take_clicks(f);
            let name = hover
                .filter(|&h| pressed == Some(h) && !f.acts_on_press(h))
                .map(|h| f.nodes[h].name.clone());
            let out = name.and_then(|n| g.press(f, res, &n));
            self.newgame_out(form, res, out);
            return;
        }
        if let Some(f) = self.sub.as_mut() {
            f.mouse_up();
            let clicks = take_clicks(f);
            if let Some(q) = self.lq.as_mut() {
                q.sync_tabs(f, res);
                let mut out = None;
                for c in &clicks {
                    out = out.or(q.button(f, res, c));
                }
                if clicks.is_empty() {
                    out = q.take_start();
                }
                self.quest_out(form, res, out);
                return;
            }
            if clicks.iter().any(|n| closes(n)) {
                self.close_sub(form);
            }
            return;
        }
        let (x, y) = self.mouse;
        let input = self.badge_input();
        if input
            && self
                .badge
                .as_mut()
                .is_some_and(|b| b.mouse_up(x, y, std::time::Instant::now()))
        {
            form.mouse_up();
            take_clicks(form);
            return;
        }
        form.mouse_up();
        for name in take_clicks(form) {
            self.press(form, res, &name, now);
        }
    }

    pub fn key(
        &mut self,
        form: &mut Form,
        res: &mut Res,
        code: &str,
        text: &str,
        mods: bool,
        now: u64,
    ) {
        if self.launcher_blocks_input() {
            if code == "Escape" && self.ask == Ask::CancelPrepare {
                self.answer(form, res, Answer::No);
            }
            return;
        }
        if let Some(w) = self.dep_win.as_mut() {
            // У списка своих клавиш нет; `Esc` — отмена выбора.
            let a = if code == "Escape" {
                Some(mv_proto::ScriptAnswer::Cancel)
            } else {
                // Поле зерна: `Ctrl+C`, `Ctrl+V`, прочие буквы с `Ctrl` — и набор кода — не вводятся.
                let k = match code {
                    "KeyV" if self.ctrl => "v",
                    "KeyC" if self.ctrl => "c",
                    "NumpadEnter" => "Enter",
                    c => c,
                };
                w.key(k, text, self.ctrl, self.shift)
            };
            if let Some(a) = a {
                self.dep_answer(form, res, a);
            }
            return;
        }
        if let Some(m) = &self.msg {
            let low = text.to_lowercase();
            let k = match code {
                "Enter" | "NumpadEnter" => "Enter",
                "Escape" => "Escape",
                _ => low.as_str(),
            };
            if let Some(a) = m.key(k) {
                self.answer(form, res, a);
            }
            return;
        }
        // Чат комнаты на экране квеста: ввод — ему.
        if self.chat_key(code, text) {
            return;
        }
        // Квест: `1`…`9` — ответ по порядку, `Esc` — вопрос о выходе; в комнате `R` у создателя —
        // вопрос «заново».
        if let Some((q, _)) = &self.quest {
            match q.hotkey(code, mods) {
                Some(QuestKey::Exit) => self.ask_quest_exit(res),
                Some(QuestKey::Replay) if self.tq.as_ref().is_some_and(|t| t.host()) => {
                    self.ask_quest_replay(res);
                }
                Some(QuestKey::Answer(id)) => self.quest_answer(form, res, id),
                _ => {}
            }
            return;
        }
        if let (Some(f), Some(m)) = (self.sub.as_mut(), self.mp.as_mut()) {
            let out = m.key(f, res, code, text, mods);
            self.mp_out(form, res, out);
            return;
        }
        if let (Some(f), Some(a)) = (self.sub.as_mut(), self.arena.as_mut()) {
            if let Some(o) = a.key(f, res, code, text, self.ctrl) {
                self.arena_out(form, res, o);
            }
            return;
        }
        if let (Some(f), Some(t)) = (self.sub.as_mut(), self.tq.as_mut()) {
            if let Some(o) = t.key(f, res, code, text, self.ctrl) {
                self.tq_out(form, res, o);
            }
            return;
        }
        if let (Some(f), Some(p)) = (self.sub.as_mut(), self.party.as_mut()) {
            if let Some(o) = p.key(f, res, code, text, self.ctrl) {
                self.party_out(form, res, o);
            }
            return;
        }
        if let (Some(f), Some(q)) = (self.sub.as_mut(), self.lq.as_mut()) {
            let out = q.key(f, res, code);
            self.quest_out(form, res, out);
            return;
        }
        // «Об авторах»: любая клавиша — в меню.
        if self.about.is_some() {
            self.about_exit(form, res);
            return;
        }
        if let (Some(f), Some(a)) = (self.sub.as_mut(), self.ach.as_mut()) {
            if a.key(f, code) {
                self.close_sub(form);
            }
            return;
        }
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.score.as_mut()) {
            let out = s.key(f, res, code);
            self.score_out(form, res, out);
            return;
        }
        if let (Some(f), Some(b)) = (self.sub.as_mut(), self.battle.as_mut()) {
            let out = b.key(f, res, code, text);
            self.battle_out(form, res, out);
            return;
        }
        if let (Some(f), Some(g)) = (self.sub.as_mut(), self.newgame.as_mut()) {
            (g.ctrl, g.ctrl_shift) = (self.ctrl, self.ctrl && self.shift);
            let out = g.key(f, res, code, text, mods);
            self.newgame_out(form, res, out);
            return;
        }
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.save.as_mut()) {
            let out = s.key(f, code);
            self.save_out(form, res, out);
            return;
        }
        // Поле строки настроек в работе забирает клавиши.
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.settings.as_mut())
            && s.edit_key(f, code, text, self.ctrl)
        {
            return;
        }
        if let Some(s) = self.settings.as_mut() {
            let out = s.key(code);
            self.settings_out(form, res, out);
            return;
        }
        if let (Some(f), Some(m)) = (self.sub.as_mut(), self.mods.as_mut()) {
            // Shift и Alt — не Ctrl: `Shift+A` вкладку не включает, буквы с Shift идут в поиск.
            let out = m.key(f, code, text, self.ctrl);
            self.mods_out(form, res, out);
            return;
        }
        if self.sub.is_some() {
            if code == "Escape" {
                self.close_sub(form);
            }
            return;
        }
        // Ввод имени и окно выбора портрета виджета игрока забирают клавиши.
        let shift = mods && !code.starts_with("Shift");
        if self.badge_input()
            && self
                .badge
                .as_mut()
                .is_some_and(|b| b.key(code, text, shift))
        {
            return;
        }
        if mods {
            return;
        }
        if let Some(b) = key_button(code) {
            self.press(form, res, b, now);
        }
    }

    fn press(&mut self, form: &mut Form, res: &mut Res, button: &str, now: u64) {
        if button == "ModsManual" {
            if let Some(path) = res
                .cfg
                .main
                .block("ML.MainForm.Panel.ModsManual.GraphButton.OnPressCode")
                .and_then(|code| {
                    code.items
                        .iter()
                        .filter_map(|v| v.value.as_param())
                        .find_map(manual_address)
                })
                .map(str::to_owned)
            {
                // Руководство мода — страница в браузере по нажатию игрока; страницы нет (старый набор
                // без справки) — у энциклопедии модов окно модов с описаниями, у другого мода — путь.
                let game = self.game.as_ref().map(|(dir, _)| dir.as_path());
                match crate::mod_util::local_page(&path, game) {
                    Some(page) if crate::mod_util::open_page(&page) => {}
                    _ if bundled_manual(&path) => self.press(form, res, "Mods", now),
                    _ => self.notice(form, res, &path),
                }
            }
            return;
        }
        // «Войти» — лобби партий сервера (адрес хоста, если сервер не задан); экран новой игры в режиме входа — из него,
        // если рейнджера с этим именем у хоста нет.
        if action(button) == Some(Action::Join) {
            self.open_party(form, res, now);
            return;
        }
        let (act, join) = match button {
            "MvJoinCreate" => (Some(Action::Open("GameSettings")), true),
            _ => (action(button), false),
        };
        match act {
            Some(Action::AskExit) => {
                let t = build::lang(&res.cfg, "FormMain.MsgExit").unwrap_or_default();
                self.msg = MsgBox::open(res, form.size, &t, Icon::Question, true, false);
            }
            Some(Action::Open(screen)) => {
                let mut notice = None;
                if let Some(mut f) = build::build(&res.cfg, screen) {
                    let r = &*res;
                    f.layout(form.size.0, form.size.1, &|k| r.frame(k));
                    f.set_active("PanelLoad", false);
                    if screen == "LoadQuest" {
                        self.lq = Some(LoadQuest::open(&mut f, res, self.quest_tab));
                    }
                    if screen == "About" {
                        self.about = Some(About::open(&mut f, res));
                    }
                    if screen == "Achievements" {
                        self.ach = Some(Achievements::open(&mut f, res, None));
                    }
                    if screen == "Score" {
                        self.score = Some(Score::open(&mut f, res));
                    }
                    if screen == "LoadRobot" {
                        self.battle = Some(LoadBattle::open(
                            &mut f,
                            res,
                            Mode::Robot,
                            self.robot_tab,
                            self.robot_dif,
                            self.game.as_ref().map(|(dir, _)| dir.as_path()),
                        ));
                    }
                    if screen == "GameSettings" {
                        let seed = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(1, |d| d.as_nanos() as u64);
                        let mut g = NewGame::open(&mut f, res, seed);
                        if join {
                            g.join_mode(&mut f, res);
                            if let Some((a, n)) = self.join_prefill.take() {
                                g.join_prefill(&mut f, res, &a, &n);
                            }
                        }
                        self.newgame = Some(g);
                    }
                    if screen == "SaveManager" {
                        let mut s = SaveLoad::open(&mut f, res);
                        s.show_host_rules(&mut f);
                        self.save = Some(s);
                    }
                    if screen == "CfgSettings" {
                        let game = self.game.as_ref().map(|(p, l)| (p.as_path(), l.as_str()));
                        let mut s = Settings::open(&mut f, res, game);
                        s.with_update(&mut f);
                        self.settings = Some(s);
                    }
                    // Моды: модов нет — сообщение вместо окна; первое открытие — предупреждение.
                    if screen == "ModsManager" {
                        let game = self.game.as_ref().map(|(p, l)| (p.as_path(), l.as_str()));
                        let m = Mods::open(&mut f, res, game);
                        if let Some(t) = m.no_mods() {
                            self.msg = MsgBox::open(res, form.size, &t, Icon::Info, false, true);
                            self.ask = Ask::Notice;
                            return;
                        }
                        notice = m.warn.clone();
                        self.mods = Some(m);
                    }
                    if screen == "LoadAB" {
                        self.battle = Some(LoadBattle::open(
                            &mut f,
                            res,
                            Mode::Arcade,
                            self.ab_tab,
                            1,
                            None,
                        ));
                    }
                    // Раздел без своей привязки HD (окно загрузки) — по центру.
                    let own_hd = matches!(
                        screen,
                        "LoadQuest"
                            | "About"
                            | "Achievements"
                            | "Score"
                            | "LoadRobot"
                            | "LoadAB"
                            | "GameSettings"
                            | "CfgSettings"
                            | "ModsManager"
                    );
                    if !own_hd && (f.size.0 > 1024 || f.size.1 != 768) {
                        let (dx, dy) = ((f.size.0 - 1024) / 2, (f.size.1 - 768) / 2);
                        for c in f.nodes[1..].iter_mut().filter(|n| n.parent == Some(1)) {
                            c.pos = (c.pos.0 + dx, c.pos.1 + dy);
                        }
                        f.relayout();
                    }
                    res.preload(&f);
                    self.sub = Some(f);
                    self.frozen = Some(now);
                    form.drop_hover();
                }
                if let Some(t) = notice {
                    // `WarningAchievements`: «информация» с одной кнопкой «отмена».
                    self.msg = MsgBox::open(res, form.size, &t, Icon::Info, false, false);
                    self.ask = Ask::Notice;
                }
            }
            Some(Action::Join) | None => {}
        }
    }

    fn answer(&mut self, form: &mut Form, res: &mut Res, a: Answer) {
        self.msg = None;
        let ask = std::mem::take(&mut self.ask);
        if ask == Ask::CancelPrepare {
            self.launcher = None;
            return;
        }
        // Обновление: ответ на предложение и перезапуск после установки — при любой кнопке.
        if ask == Ask::Update {
            if a == Answer::Yes {
                crate::selfupdate::accept();
            } else {
                crate::selfupdate::decline();
            }
            return;
        }
        if ask == Ask::UpdateRestart {
            crate::selfupdate::request_restart();
            self.quit = true;
            return;
        }
        // Одноимённая зависимость: «ОК» — список вариантов, «Отмена» — отказ.
        if ask == Ask::ModsDep {
            let out = self.mods.as_mut().map(|m| {
                if a == Answer::Yes {
                    Some(m.dep_list())
                } else {
                    m.dep_cancel();
                    None
                }
            });
            self.mods_out(form, res, out.flatten());
            return;
        }
        if ask == Ask::Pilot {
            if a == Answer::Yes {
                self.pilot_list(res, form.size);
            } else {
                self.whose = None;
            }
            return;
        }
        if ask == Ask::RetryMods {
            if a == Answer::Yes {
                self.apply_download(form, res, self.party.is_none());
            } else {
                crate::modsync::keep_choice();
            }
            return;
        }
        // Если запись не удалась, окно и сделанный выбор остаются для повтора.
        if ask == Ask::ModsOrder {
            if let (Some(m), Answer::Yes) = (self.mods.as_ref(), a) {
                let out = m.write();
                self.mods_out(form, res, Some(out));
            } else {
                self.close_sub(form);
            }
            return;
        }
        if a != Answer::Yes {
            return;
        }
        match ask {
            Ask::Exit => self.quit = true,
            Ask::Notice | Ask::Update | Ask::UpdateRestart | Ask::CancelPrepare => {}
            Ask::ModsOrder | Ask::ModsDep | Ask::Pilot | Ask::RetryMods => {}
            Ask::Mods => {
                if let (Some(f), Some(m)) = (self.sub.as_mut(), self.mods.as_mut()) {
                    m.confirm(f);
                }
            }
            Ask::SaveDelete => {
                if let (Some(f), Some(s)) = (self.sub.as_mut(), self.save.as_mut())
                    && let Err(e) = s.delete(f, res)
                {
                    self.notice_error(form, res, &e);
                }
            }
            Ask::SaveLacks => {
                if let Some(path) = self.save.as_ref().and_then(SaveLoad::selected_path) {
                    self.load_saved(res, form.size, path);
                }
            }
            Ask::TqLeave => {
                if let (Some(t), Some(f)) = (self.tq.as_mut(), self.sub.as_mut()) {
                    t.confirmed_leave(f, res);
                }
            }
            Ask::QuestExit => {
                self.quest_left = true;
                self.quest_close(form, res);
            }
            Ask::QuestReplay => {
                if let Some(t) = self.tq.as_ref() {
                    t.restart();
                }
            }
            Ask::ScoreDelete | Ask::ScoreClear => {
                if let (Some(f), Some(s)) = (self.sub.as_mut(), self.score.as_mut()) {
                    if ask == Ask::ScoreDelete {
                        s.delete(f, res);
                    } else {
                        s.clear(f, res);
                    }
                }
            }
        }
    }

    fn battle_out(&mut self, form: &mut Form, res: &mut Res, out: Option<load_battle::Out>) {
        match out {
            Some(load_battle::Out::Close) => self.close_sub(form),
            Some(load_battle::Out::Multiplayer)
                if self.battle.as_ref().is_some_and(|b| b.mode == Mode::Arcade) =>
            {
                self.open_arena(form, res, None)
            }
            // Своё лобби спрятано: лаунчер MatrixNet поверх окна.
            Some(load_battle::Out::Multiplayer) if crate::matrixnet::launcher::old_lobby() => {
                self.open_mp(form, res)
            }
            Some(load_battle::Out::Multiplayer) => self.open_launcher(form, res),
            Some(load_battle::Out::Start { map, dif, id }) => {
                let robot = self.battle.as_ref().is_some_and(|b| b.mode == Mode::Robot);
                println!("бой из меню: {map}, сложность {dif}");
                if !robot {
                    self.launch = Some(Launch {
                        what: LaunchKind::Arcade(map),
                        pilot: String::new(),
                    });
                    return;
                }
                if self.robot.is_some() {
                    return;
                }
                let started = match &self.game {
                    Some((dir, lang)) => super::robot_battle::start(res, dir, lang, &id, &map, dif),
                    None => Err("Нет папки установки игры.".to_string()),
                };
                match started {
                    Ok(b) => {
                        println!("планетарный бой запущен: {map}, сложность {}", 20 + dif);
                        // Вид фона перед боем — группа 3.
                        super::jump::note_style(3, 0);
                        self.robot = Some(b);
                    }
                    Err(text) => {
                        self.msg = MsgBox::open(res, form.size, &text, Icon::Error, false, true);
                        if self.msg.is_some() {
                            self.ask = Ask::Notice;
                        }
                    }
                }
            }
            None => {}
        }
    }

    /// «Мультиплеер» экрана боёв: та же форма `LoadRobot` заново — под экран мультиплеера.
    fn open_mp(&mut self, form: &mut Form, res: &mut Res) {
        let frozen = self.frozen;
        self.close_sub(form);
        let Some(mut f) = build::build(&res.cfg, "LoadRobot") else {
            return;
        };
        let r = &*res;
        f.layout(form.size.0, form.size.1, &|k| r.frame(k));
        f.set_active("PanelLoad", false);
        let game = self.game.as_ref().map(|(p, _)| p.clone());
        let m = Multiplayer::open(&mut f, res, game.as_deref());
        res.preload(&f);
        self.sub = Some(f);
        self.mp = Some(m);
        self.frozen = frozen;
        form.drop_hover();
    }

    /// Ответ мультиплеера: назад на экран боёв или окно с текстом.
    fn mp_out(&mut self, form: &mut Form, res: &mut Res, out: Option<multiplayer::Out>) {
        match out {
            Some(multiplayer::Out::Back) => {
                let frozen = self.frozen;
                self.close_sub(form);
                self.press(form, res, "LoadRobot", 0);
                if frozen.is_some() {
                    self.frozen = frozen;
                }
            }
            Some(multiplayer::Out::Notice(text)) => {
                let text = multiplayer::glyphs(&text);
                self.msg = MsgBox::open(res, form.size, &text, Icon::Info, false, true);
                if self.msg.is_some() {
                    self.ask = Ask::Notice;
                }
            }
            None => {}
        }
    }

    /// Мультиплеер (журнал шагов): страница, строки, лобби.
    pub fn mp_state(&self) -> Option<String> {
        self.mp.as_ref().map(Multiplayer::state)
    }

    /// «Мультиплеер» экрана аркадных боёв: та же форма `LoadAB` заново — под лобби боя арены; `link` — связь
    /// с лобби (возврат из боя).
    pub fn open_arena(
        &mut self,
        form: &mut Form,
        res: &mut Res,
        link: Option<crate::arena_link::ArenaLink>,
    ) {
        let frozen = self.frozen;
        self.close_sub(form);
        let Some(mut f) = build::build(&res.cfg, "LoadAB") else {
            return;
        };
        let r = &*res;
        f.layout(form.size.0, form.size.1, &|k| r.frame(k));
        f.set_active("PanelLoad", false);
        let a = super::arena_lobby::ArenaScreen::open(&mut f, res, self.game.clone(), link);
        res.preload(&f);
        self.sub = Some(f);
        self.arena = Some(a);
        self.frozen = frozen;
        form.drop_hover();
    }

    /// Ответ лобби арены: назад к экрану арен или окно с текстом.
    fn arena_out(&mut self, form: &mut Form, res: &mut Res, out: super::arena_lobby::Out) {
        match out {
            super::arena_lobby::Out::Back => {
                let frozen = self.frozen;
                self.close_sub(form);
                self.press(form, res, "LoadAB", 0);
                if frozen.is_some() {
                    self.frozen = frozen;
                }
            }
            super::arena_lobby::Out::Notice(text) => {
                let text = multiplayer::glyphs(&text);
                self.msg = MsgBox::open(res, form.size, &text, Icon::Info, false, true);
                if self.msg.is_some() {
                    self.ask = Ask::Notice;
                }
            }
        }
    }

    /// «Мультиплеер» экрана текстовых квестов: та же форма `LoadQuest` заново — под комнату квеста.
    fn open_tq(&mut self, form: &mut Form, res: &mut Res) {
        let frozen = self.frozen;
        let tab = self.lq.as_ref().map_or(self.quest_tab, |q| q.tab);
        self.close_sub(form);
        let Some(mut f) = build::build(&res.cfg, "LoadQuest") else {
            return;
        };
        let r = &*res;
        f.layout(form.size.0, form.size.1, &|k| r.frame(k));
        f.set_active("PanelLoad", false);
        let t = super::tq_lobby::TqLobby::open(&mut f, res, tab, self.game.clone());
        res.preload(&f);
        self.sub = Some(f);
        self.tq = Some(t);
        self.frozen = frozen;
        form.drop_hover();
    }

    /// Из комнаты квеста — на экран квестов.
    fn tq_back(&mut self, form: &mut Form, res: &mut Res) {
        let frozen = self.frozen;
        self.close_sub(form);
        self.press(form, res, "LoadQuest", 0);
        if frozen.is_some() {
            self.frozen = frozen;
        }
    }

    /// Ответ комнаты квеста: назад, окно с текстом, экран квеста, конец комнаты.
    fn tq_out(&mut self, form: &mut Form, res: &mut Res, out: super::tq_lobby::Out) {
        match out {
            super::tq_lobby::Out::ConfirmLeave(text) => {
                self.msg = MsgBox::open(res, form.size, &text, Icon::Question, true, false);
                if self.msg.is_some() {
                    self.ask = Ask::TqLeave;
                }
            }
            super::tq_lobby::Out::Back => self.tq_back(form, res),
            super::tq_lobby::Out::Notice(text) => self.tq_notice(form, res, &text),
            super::tq_lobby::Out::Screen(s) => self.tq_screen(form, res, s),
            super::tq_lobby::Out::Closed(text) => {
                if let Some((QuestRun::Net(_), _)) = self.quest {
                    self.quest = None;
                }
                self.tq_back(form, res);
                self.tq_notice(form, res, &text);
            }
        }
    }

    fn tq_notice(&mut self, form: &Form, res: &mut Res, text: &str) {
        let text = multiplayer::glyphs(text);
        let size = self.quest.as_ref().map_or(form.size, |(_, f)| f.size);
        self.msg = MsgBox::open(res, size, &text, Icon::Info, false, true);
        if self.msg.is_some() {
            self.ask = Ask::Notice;
        }
    }

    /// Экран квеста комнаты: открыть, обновить (голоса, смена) или закрыть по итогу.
    fn tq_screen(&mut self, form: &mut Form, res: &mut Res, s: Box<mv_proto::QuestScreen>) {
        if s.closed {
            if let Some((QuestRun::Net(_), _)) = self.quest {
                self.quest = None;
            }
            if s.outcome == Some(0)
                && let Some(n) = load_quest::number(&s.name)
                && let Err(e) = super::menu_quest::save_win(n)
            {
                eprintln!("QuestComplate.dat: {e}");
            }
            println!(
                "квест комнаты {}: итог {}",
                s.name,
                match s.outcome {
                    Some(0) => "победа",
                    Some(2) => "смерть",
                    _ => "провал",
                }
            );
            form.drop_hover();
            return;
        }
        if matches!(self.quest, Some((QuestRun::Local(_), _))) {
            return;
        }
        if self.quest.is_none() {
            let Some(mut qf) = build::build(&res.cfg, "PlanetQuest") else {
                return;
            };
            let r = &*res;
            qf.layout(form.size.0, form.size.1, &|k| r.frame(k));
            qf.set_active("PanelLoad", false);
            println!("квест комнаты: {}", s.name);
            self.quest_bars = Default::default();
            self.quest = Some((QuestRun::Net(s.clone()), qf));
        }
        let Some((run, qf)) = self.quest.as_mut() else {
            return;
        };
        *run = QuestRun::Net(s);
        let font = res.font("Font.2Normal");
        let qfont = res.font(super::settings::quest_font());
        let tq = self.tq.as_ref();
        let mut shown = run.screen().clone();
        let members = tq
            .and_then(|t| t.room())
            .map(|r| r.players.clone())
            .unwrap_or_default();
        let winner = tq.and_then(|t| t.verdict.map(|(id, _)| id));
        if let Some(id) = qf.find("ActionListWindow") {
            qf.nodes[id].p.insert(
                "MvVote".into(),
                winner.map_or_else(String::new, |a| a.to_string()),
            );
        }
        for member in members.iter().take(8) {
            let voted = shown.answers.iter().any(|a| a.voters.contains(&member.id));
            let state = if member.watching {
                "в лобби"
            } else if voted {
                "голос есть"
            } else {
                "выбирает"
            };
            shown
                .params
                .push(format!("{} - {state}", member.name.replace(['<', '>'], "")));
        }
        if members.len() > 8 {
            shown.params.push(format!("Ещё {}", members.len() - 8));
        }
        super::pquest::fill(
            qf,
            &shown,
            &|p| {
                tq.map(|t| {
                    format!(
                        "<color=74,185,248>{}</color>",
                        t.name_of(p).replace(['<', '>'], "")
                    )
                })
                .unwrap_or_default()
            },
            font.as_deref(),
            qfont.as_deref(),
            res.font("Font.2Fix").as_deref(),
        );
        super::pquest::prepare(qf, res);
        if let Some(t) = &mut self.tq
            && let Some(pa) = qf.find("ActionListWindow")
        {
            t.voters.clear();
            for (i, a) in shown.answers.iter().enumerate() {
                let Some(line) = qf.find(&format!("PQLine{i}")) else {
                    continue;
                };
                for (n, id) in a.voters.iter().take(3).enumerate() {
                    if let Some(p) = members.iter().find(|p| p.id == *id) {
                        let slot = super::pquest::voter_slot(qf, pa, line, n);
                        t.voters.add(qf, slot, 36, &p.face);
                    }
                }
            }
        }
        super::pquest::hover(qf);
    }

    /// Комната квеста (журнал шагов).
    pub fn tq_state(&self) -> Option<String> {
        let t = self.tq.as_ref()?;
        let chat = if self.chat_shown() {
            format!(
                "чат экрана квеста {}",
                if self.chat.open {
                    "открыт"
                } else {
                    "закрыт"
                }
            )
        } else {
            t.chat.state()
        };
        Some(format!("{}; {chat}", t.state()))
    }

    /// Лобби арены (журнал шагов).
    pub fn arena_state(&self) -> Option<String> {
        let a = self.arena.as_ref()?;
        Some(format!("{}; {}", a.state(), a.chat.state()))
    }

    /// Условие шага без рук `until:<…>` лобби арены или комнаты квеста; экран квеста комнаты: `screen` — открыт,
    /// `noscreen` — нет, `outcome` — на нём кнопка исхода, `voters` — за ответ уже кто-то голосует.
    pub fn arena_until(&self, cond: &str) -> bool {
        let net = match &self.quest {
            Some((QuestRun::Net(s), _)) => Some(s),
            _ => None,
        };
        match cond {
            "screen" => net.is_some(),
            "noscreen" => net.is_none(),
            "outcome" => net.is_some_and(|s| s.outcome.is_some()),
            "voters" => net.is_some_and(|s| s.answers.iter().any(|a| !a.voters.is_empty())),
            _ => {
                self.arena.as_ref().is_some_and(|a| a.until(cond))
                    || self.tq.as_ref().is_some_and(|t| t.until(cond))
            }
        }
    }

    /// Шаг без рук `vote`: голос за первый доступный ответ экрана квеста комнаты.
    pub fn vote_first(&mut self) {
        let id = match &self.quest {
            Some((QuestRun::Net(s), _)) => s.answers.iter().find(|a| !a.gray).map(|a| a.id),
            _ => None,
        };
        if let (Some(id), Some(t)) = (id, self.tq.as_ref()) {
            t.vote(id);
        }
    }

    /// Ответ «Новой игры»: в меню или «ОК» — новая галактика со случайным зерном (запуск партии — владельцу меню).
    fn newgame_out(&mut self, form: &mut Form, res: &mut Res, out: Option<new_game::Out>) {
        match out {
            // Экран создания в режиме входа — назад в лобби «ВОЙТИ», откуда пришли.
            Some(new_game::Out::Close)
                if self.newgame.as_ref().is_some_and(|g| g.join.is_some()) =>
            {
                let now = self.frozen.unwrap_or(0);
                self.open_party(form, res, now);
            }
            Some(new_game::Out::Close) => self.close_sub(form),
            Some(new_game::Out::Start) => {
                let Some(g) = &self.newgame else {
                    return;
                };
                let (character, background) = g.choice();
                if let Some(addr) = g.join.clone() {
                    println!("вход из меню: {addr}");
                    self.launch = Some(Launch {
                        what: LaunchKind::Join {
                            addr,
                            ranger: mv_proto::NewRanger {
                                race: g.race.min(4) as u8,
                                face: g.face as i32,
                                character,
                                background,
                                skills: g.skills,
                                items: g.items,
                            },
                        },
                        pilot: g.name.clone(),
                    });
                    return;
                }
                // Своё зерно (`SEED`) — только со своими правилами партии; создание любой его стирает.
                let seed = (self.seed.take().filter(|_| g.seed_asked()))
                    .map_or_else(|| (clock_seed() as i32 & i32::MAX).max(1), |s| s as i32);
                println!("новая игра из меню: зерно {seed}");
                self.launch = Some(Launch {
                    what: LaunchKind::New {
                        rules: g.party_rules(),
                        seed,
                        race: g.race.min(4) as u8,
                        character,
                        background,
                        levels: g.levels,
                        face: g.face as i32,
                        skills: g.skills,
                        items: g.items,
                        iron: g.iron,
                    },
                    pilot: g.name.clone(),
                });
            }
            None => {}
        }
    }

    /// Запустить партию из сохранения `path`, выбранного в окне загрузки: своим рейнджером, а если среди нескольких его не
    /// узнать — вопрос и выбор из списка.
    fn load_saved(&mut self, res: &mut Res, size: (i32, i32), path: PathBuf) {
        println!("загрузка из меню: {}", path.display());
        let head = self
            .save
            .as_ref()
            .and_then(SaveLoad::selected_pilot)
            .unwrap_or_default();
        let names = mv_server::savegame::player_names(&path).unwrap_or_default();
        // Имя виджета и имя последнего входа в чужую партию: рейнджера там могли назвать иначе.
        let joined = new_game::saved_join().1.unwrap_or_default();
        if let Some(p) = own_pilot(&names, &head, &[&crate::profile::get().name, &joined]) {
            self.launch_saved(res, size, path, p);
            return;
        }
        self.whose = Some((path, names));
        self.msg = MsgBox::open(res, size, NO_PILOT, Icon::Question, true, false);
        if self.msg.is_some() {
            self.ask = Ask::Pilot;
        } else {
            self.pilot_list(res, size);
        }
    }

    /// Список «за кого продолжить» сохранения [`Self::whose`]. Заголовок окна — одна строка без переноса: длинный
    /// обрезался бы с обеих сторон.
    fn pilot_list(&mut self, res: &mut Res, size: (i32, i32)) {
        let Some((_, names)) = &self.whose else {
            return;
        };
        let ask = mv_proto::ScriptAsk::List {
            title: WHOSE.into(),
            items: names.clone(),
            dx: 0,
            dy: 0,
        };
        self.dep_win = super::script_ask::ScriptWin::open(res, size, PILOT_ID, &ask);
    }

    fn launch_saved(&mut self, res: &mut Res, size: (i32, i32), path: PathBuf, pilot: String) {
        if let Err(e) = crate::modsync::use_saved(&path) {
            self.error_box(res, size, &e);
            return;
        }
        self.launch = Some(Launch {
            what: LaunchKind::Sav(path),
            pilot,
        });
    }

    /// Ответ окна загрузки: в меню, загрузка (запуск партии — владельцу меню), вопрос об удалении или о модах.
    fn save_out(&mut self, form: &mut Form, res: &mut Res, out: Option<save_load::Out>) {
        let (text, ask) = match out {
            Some(save_load::Out::Close) => {
                self.close_sub(form);
                return;
            }
            Some(save_load::Out::Load(path)) => {
                let lacks = if crate::modsync::saved_choice(&path).is_some() {
                    vec![]
                } else {
                    super::mods::save_lacks(&path)
                };
                if lacks.is_empty() {
                    self.load_saved(res, form.size, path);
                    return;
                }
                println!("загрузка из меню: не включены моды {}", lacks.join(", "));
                (super::mods::lacks_text(&lacks), Ask::SaveLacks)
            }
            Some(save_load::Out::AskDelete) => {
                let Some(s) = self.save.as_ref() else {
                    return;
                };
                (s.delete_text(res), Ask::SaveDelete)
            }
            // Сохранять из главного меню нечего: окно здесь только в режиме «загрузить».
            Some(save_load::Out::Save { .. }) | None => return,
        };
        let two = matches!(ask, Ask::SaveDelete | Ask::SaveLacks);
        let icon = if two { Icon::Question } else { Icon::Info };
        self.msg = MsgBox::open(res, form.size, &text, icon, two, !two);
        if self.msg.is_some() {
            self.ask = ask;
        }
    }

    /// Ответ настроек: в меню или сообщение набора.
    fn settings_out(&mut self, form: &mut Form, res: &mut Res, out: Option<settings::Out>) {
        if matches!(out, Some(settings::Out::Close | settings::Out::Restart))
            && crate::modsync::follow(settings::server(), false)
        {
            self.restart = true;
        }
        match out {
            Some(settings::Out::Close) => self.close_sub(form),
            Some(settings::Out::Restart) => {
                self.close_sub(form);
                self.restart = true;
            }
            Some(out @ (settings::Out::Notice(_) | settings::Out::Failed(_))) => {
                let (text, icon) = match out {
                    settings::Out::Failed(t) => (t, Icon::Error),
                    settings::Out::Notice(t) => (t, Icon::Info),
                    _ => return,
                };
                self.msg = MsgBox::open(res, form.size, &text, icon, false, true);
                if self.msg.is_some() {
                    self.ask = Ask::Notice;
                }
            }
            Some(settings::Out::UpdateCheck) => {
                crate::selfupdate::check(crate::selfupdate::servers(settings::server()));
            }
            None => {}
        }
    }

    /// Обновление клиента: итог проверки или загрузки — окном, когда другого окна
    /// нет; строка обновления в открытых настройках — по ходу. Предложение проверки при запуске ждёт самого
    /// меню или настроек: в других разделах игрок занят, и `Enter` ввода не должен стать ответом «да».
    fn self_update(&mut self, res: &mut Res, size: (i32, i32)) {
        if let (Some(f), Some(s)) = (self.sub.as_mut(), self.settings.as_mut()) {
            s.update_tick(f);
        }
        if self.asking() || self.restart {
            return;
        }
        if let Some((text, at)) = self.refusal.take() {
            use crate::selfupdate::{State, question, state};
            if state() == State::Checking && at.elapsed() < REFUSAL_WAIT {
                self.refusal = Some((text, at));
                return;
            }
            if question().is_none() {
                self.error_box(res, size, &text);
                return;
            }
        }
        use crate::selfupdate::Event;
        let (text, icon, two, ask) = match crate::selfupdate::take_event() {
            Some(Event::Notice(t)) => (t, Icon::Info, false, Ask::Notice),
            Some(Event::Failed(t)) => (t, Icon::Error, false, Ask::Notice),
            Some(Event::Installed(t)) => (t, Icon::Info, false, Ask::UpdateRestart),
            None => match crate::selfupdate::question() {
                Some(q) if !q.at_start || self.may_offer() => {
                    (q.text, Icon::Question, true, Ask::Update)
                }
                _ => return,
            },
        };
        // Обновление установлено — перезапуск при любом выходе: кнопкой окна или крестиком самого окна программы
        // (сообщение обещает перезапуск).
        if ask == Ask::UpdateRestart {
            crate::selfupdate::request_restart();
        }
        self.msg = MsgBox::open(res, size, &text, icon, two, !two);
        if self.msg.is_some() {
            self.ask = ask;
        } else if ask == Ask::Update {
            crate::selfupdate::decline();
        } else if ask == Ask::UpdateRestart {
            self.quit = true;
        }
    }

    /// Ответ окна модов: закрыть, сообщение (у «Информации» и «Проблем» — текст по левому краю) или вопрос.
    fn mods_out(&mut self, form: &mut Form, res: &mut Res, out: Option<mods::Out>) {
        let (text, icon, two, ask, left) = match out {
            Some(mods::Out::Close) => {
                self.close_sub(form);
                return;
            }
            Some(mods::Out::Download) => {
                self.download_all = true;
                return;
            }
            Some(mods::Out::Restart) => {
                self.close_sub(form);
                self.restart = true;
                return;
            }
            Some(mods::Out::Notice(t, icon, left)) => (t, icon, false, Ask::Notice, left),
            Some(mods::Out::Ask(t)) => (t, Icon::Question, true, Ask::Mods, false),
            Some(mods::Out::AskOrder(t)) => (t, Icon::Warning, true, Ask::ModsOrder, false),
            Some(mods::Out::AskDep(t)) => (t, Icon::Info, true, Ask::ModsDep, false),
            Some(mods::Out::ChooseDep(title, items)) => {
                let ask = mv_proto::ScriptAsk::List {
                    title,
                    items,
                    dx: 0,
                    dy: 0,
                };
                self.dep_win = super::script_ask::ScriptWin::open(res, form.size, 0, &ask);
                if self.dep_win.is_none()
                    && let Some(m) = self.mods.as_mut()
                {
                    m.dep_cancel();
                }
                return;
            }
            None => return,
        };
        self.msg = MsgBox::open(res, form.size, &text, icon, two, true);
        if let Some(m) = self.msg.as_mut() {
            self.ask = ask;
            if left && let Some(id) = m.form.find("Text") {
                m.form.nodes[id].p.insert("AlignX".into(), "Left".into());
            }
            // Источник мода — ссылками.
            m.links(res, &mv_data::modinfo::SOURCES.map(|s| s.1));
        }
    }

    /// Моды (журнал шагов): вкладка, включённые.
    pub fn mods_state(&self) -> Option<String> {
        self.mods.as_ref().map(Mods::state)
    }

    /// Настройки (журнал шагов): режим, группа, прокрутка, сменённые значения.
    pub fn settings_state(&self) -> Option<String> {
        self.settings.as_ref().map(Settings::state)
    }

    /// Выбранный сейв окна загрузки (журнал шагов).
    pub fn save_selected(&self) -> Option<String> {
        self.save
            .as_ref()
            .map(|s| format!("сейв {}", s.selected().unwrap_or("—")))
    }

    /// «Новая игра» (журнал шагов): раса, характер, имя, сложность.
    pub fn newgame_state(&self) -> Option<String> {
        self.newgame.as_ref().map(|g| {
            format!(
                "раса {} характер {} имя «{}» сложность {}%{}",
                new_game::RACES[g.race],
                g.chr,
                g.name,
                new_game::percent(&g.levels),
                if g.rules.shown {
                    format!("; {}", g.rules.state())
                } else {
                    String::new()
                }
            )
        })
    }

    /// Выбранная запись экрана боёв (журнал шагов).
    pub fn battle_selected(&self) -> Option<String> {
        self.battle.as_ref().map(|b| {
            format!(
                "{} вкладка {} сложность {}",
                b.selected().unwrap_or("—"),
                b.tab,
                b.dif
            )
        })
    }

    /// Ответ экрана рекордов: в меню или вопрос.
    fn score_out(&mut self, form: &mut Form, res: &mut Res, out: Option<score::Out>) {
        let (text, ask) = match (out, self.score.as_ref()) {
            (Some(score::Out::Close), _) => {
                self.close_sub(form);
                return;
            }
            (Some(score::Out::AskDelete), Some(s)) => (s.ask_delete(res), Ask::ScoreDelete),
            (Some(score::Out::AskClear), _) => (
                build::lang(&res.cfg, "FormScore.QueryClear").unwrap_or_default(),
                Ask::ScoreClear,
            ),
            _ => return,
        };
        self.msg = MsgBox::open(res, form.size, &text, Icon::Question, true, false);
        if self.msg.is_some() {
            self.ask = ask;
        }
    }

    /// Крестик или `Esc` на экране квеста: вопрос `FormGameMenu.QExit`; «да» — назад в список.
    fn ask_quest_exit(&mut self, res: &mut Res) {
        let size = self.quest.as_ref().map_or((1280, 720), |(_, f)| f.size);
        let t = if matches!(self.quest, Some((QuestRun::Net(_), _))) {
            "Вернуться в комнату? Квест продолжится без вашего голоса. Вы сможете вернуться к игре."
                .into()
        } else {
            build::lang(&res.cfg, "FormGameMenu.QExit").unwrap_or_default()
        };
        self.msg = MsgBox::open(res, size, &t, Icon::Question, true, false);
        if self.msg.is_some() {
            self.ask = Ask::QuestExit;
        }
    }

    /// `R` в квесте комнаты (у создателя): вопрос `Planet.NotCivil.QuestPlay.MsgLoad` — квест заново у всех.
    fn ask_quest_replay(&mut self, res: &mut Res) {
        let size = self.quest.as_ref().map_or((1280, 720), |(_, f)| f.size);
        let t = build::lang(&res.cfg, "Planet.NotCivil.QuestPlay.MsgLoad").unwrap_or_default();
        self.msg = MsgBox::open(res, size, &t, Icon::Question, true, false);
        if self.msg.is_some() {
            self.ask = Ask::QuestReplay;
        }
    }

    /// Ответ в квесте: следующий экран или исход. В комнате —
    /// голос: экран пришлёт сервер.
    fn quest_answer(&mut self, form: &mut Form, res: &mut Res, id: i32) {
        let Some((run, qf)) = self.quest.as_mut() else {
            return;
        };
        let q = match run {
            QuestRun::Local(q) => q,
            QuestRun::Net(_) => {
                if let Some(t) = self.tq.as_ref() {
                    t.vote(id);
                }
                return;
            }
        };
        match q.answer(id) {
            Some(end) => {
                if end == End::Win
                    && let Some(n) = load_quest::number(&q.id)
                    && let Err(e) = super::menu_quest::save_win(n)
                {
                    eprintln!("QuestComplate.dat: {e}");
                }
                println!("квест из меню {}: {end:?}", q.id);
                self.quest_end = Some(end);
                self.quest_close(form, res);
            }
            None => {
                let font = res.font("Font.2Normal");
                let qfont = res.font(super::settings::quest_font());
                super::pquest::fill(
                    qf,
                    &q.screen,
                    &|_| String::new(),
                    font.as_deref(),
                    qfont.as_deref(),
                    res.font("Font.2Fix").as_deref(),
                );
                super::pquest::prepare(qf, res);
                super::pquest::hover(qf);
            }
        }
    }

    /// Назад из квеста в список (вкладка — та же, прохождения перечитаны). Квест комнаты — выход из комнаты на экран
    /// квестов.
    fn quest_close(&mut self, form: &mut Form, res: &mut Res) {
        if let Some((QuestRun::Net(_), _)) = self.quest {
            self.quest = None;
            if let Some(t) = &mut self.tq {
                t.return_to_lobby();
            }
            form.drop_hover();
            return;
        }
        self.quest = None;
        if let (Some(f), Some(q)) = (self.sub.as_mut(), self.lq.as_mut()) {
            q.reload(f, res);
        }
        form.drop_hover();
    }

    /// Ответ экрана квестов: «в меню» или «Старт» (запуск без партии — следующим шагом: пока в журнал).
    fn quest_out(&mut self, form: &mut Form, res: &mut Res, out: Option<load_quest::Out>) {
        match out {
            Some(load_quest::Out::Close) => self.close_sub(form),
            Some(load_quest::Out::Multiplayer) => self.open_tq(form, res),
            Some(load_quest::Out::Start(id)) => {
                // Запуск: квест — имя блока записи; экран квеста без снимка и шторок.
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(1, |d| d.subsec_nanos());
                let Some(q) = super::menu_quest::start(res, &id, seed) else {
                    eprintln!("квест из меню {id}: не запустился");
                    let t = format!(
                        "Квест «{id}» не запустился: его файла нет или он испорчен. Если квест из мода, скачайте мод заново."
                    );
                    self.notice_error(form, res, &t);
                    return;
                };
                let Some(mut qf) = build::build(&res.cfg, "PlanetQuest") else {
                    return;
                };
                let r = &*res;
                qf.layout(form.size.0, form.size.1, &|k| r.frame(k));
                qf.set_active("PanelLoad", false);
                let font = res.font("Font.2Normal");
                let qfont = res.font(super::settings::quest_font());
                super::pquest::fill(
                    &mut qf,
                    &q.screen,
                    &|_| String::new(),
                    font.as_deref(),
                    qfont.as_deref(),
                    res.font("Font.2Fix").as_deref(),
                );
                super::pquest::prepare(&qf, res);
                println!("квест из меню: {id}");
                self.started = Some(id);
                self.quest_bars = Default::default();
                self.quest = Some((QuestRun::Local(Box::new(q)), qf));
            }
            None => {}
        }
    }

    /// Идёт квест из меню (журнал шагов): имя и первые ответы.
    pub fn quest_state(&self) -> Option<String> {
        self.quest.as_ref().map(|(q, _)| {
            let a: Vec<String> = q
                .screen()
                .answers
                .iter()
                .map(|a| {
                    let v = if a.voters.is_empty() {
                        String::new()
                    } else {
                        format!("({})", a.voters.len())
                    };
                    format!("{}{}{v}", a.id, if a.gray { "·" } else { "" })
                })
                .collect();
            format!("квест {} ответы [{}]", q.id(), a.join(" "))
        })
    }

    /// Выбранный квест на экране квестов (журнал шагов).
    pub fn quest_selected(&self) -> Option<&str> {
        self.lq.as_ref().and_then(|q| q.selected())
    }

    /// Возврат из раздела — меню открывается заново: фон с начала, ролик корабля выбирается снова.
    fn close_sub(&mut self, form: &mut Form) {
        if let Some(q) = self.lq.take() {
            self.quest_tab = q.tab;
        }
        self.about = None;
        self.ach = None;
        self.score = None;
        self.newgame = None;
        self.save = None;
        if self.settings.is_some() && form.size.1 > FON_H {
            self.strip.source = self.sub.take().map(Box::new);
        }
        self.settings = None;
        self.mods = None;
        if let Some(mut m) = self.mp.take() {
            m.close();
        }
        if let Some(mut a) = self.arena.take() {
            a.close();
        }
        if let Some(mut t) = self.tq.take() {
            t.close();
        }
        self.party = None;
        if let Some(b) = self.battle.take() {
            match b.mode {
                Mode::Robot => {
                    self.robot_tab = b.tab;
                    self.robot_dif = b.dif;
                }
                Mode::Arcade => self.ab_tab = b.tab,
            }
        }
        self.sub = None;
        self.frozen = None;
        self.scroll = Scroll::default();
        for s in &mut self.ships {
            s.fresh = true;
        }
        form.drop_hover();
    }

    /// Игрок в самом меню или в настройках: предложение обновиться его не прервёт.
    fn may_offer(&self) -> bool {
        (self.sub.is_none() || self.settings.is_some())
            && !self.badge.as_ref().is_some_and(|b| b.modal())
            && !self.settings.as_ref().is_some_and(|s| s.editing())
            && self.quest.is_none()
            && self.launcher.is_none()
            && !self.robot_running()
    }

    fn mod_sync(&mut self, form: &mut Form, res: &mut Res) {
        let text = (crate::selfupdate::progress_line())
            .or_else(crate::modsync::progress_line)
            .unwrap_or_else(|| self.version.clone());
        if text != self.version_shown {
            form.set_text("LVersion", &text);
            self.version_shown = text;
        }
        let idle = self.sub.is_none()
            && self.msg.is_none()
            && self.quest.is_none()
            && self.launch.is_none()
            && !self.robot_running();
        // Набор партии — только для неё: из лобби вышли, не войдя, — снова свой.
        if idle && !self.restart {
            if crate::modsync::own_set() {
                self.restart = true;
            } else {
                self.apply_download(form, res, true);
            }
        }
    }

    fn apply_download(&mut self, form: &mut Form, res: &mut Res, idle: bool) {
        let result = if idle {
            crate::modsync::take_idle()
        } else {
            crate::modsync::take_fresh()
        };
        match result {
            Ok(true) => {
                if !idle {
                    self.close_sub(form);
                }
                self.restart = true;
            }
            Ok(false) => {}
            Err(e) => {
                self.msg = MsgBox::open(
                    res,
                    form.size,
                    &format!("{e} Повторить запись набора модов?"),
                    Icon::Error,
                    true,
                    true,
                );
                if self.msg.is_some() {
                    self.ask = Ask::RetryMods;
                } else {
                    eprintln!("{e}");
                    crate::modsync::keep_choice();
                }
            }
        }
    }

    /// Раздел открыт (для снимков и проверок).
    pub fn sub_screen(&self) -> Option<&str> {
        self.sub.as_ref().map(|f| f.screen.as_str())
    }

    /// Окно-вопрос открыто.
    pub fn asking(&self) -> bool {
        self.msg.is_some() || self.dep_win.is_some()
    }

    /// Нажатие в набор чит-кода. Без партии работает только
    /// `SEED`: на экране новой игры при нажатой «Тонкой настройке» — ввод зерна генерации. Своего ещё
    /// нет — до окна заводится случайное.
    pub fn cheat_key(&mut self, res: &mut Res, size: (i32, i32), code: &str) {
        if self.launcher.is_some() || self.asking() {
            return;
        }
        let Some(c) = self.typing.press(crate::cheat::vk(code)) else {
            return;
        };
        if mv_core::cheat::find("SEED") != Some(c)
            || !self.newgame.as_ref().is_some_and(|g| g.seed_asked())
        {
            return;
        }
        let seed = *(self.seed).get_or_insert_with(|| crate::cheat::random_seed(clock_seed()));
        let ask = mv_proto::ScriptAsk::Text {
            title: crate::cheat::SEED_TITLE.into(),
            text: seed.to_string(),
            len: crate::cheat::SEED_LEN,
            dx: 0,
            dy: 0,
        };
        self.dep_win = super::script_ask::ScriptWin::open(res, size, SEED_ID, &ask);
    }

    /// Ответ списка вариантов одноимённой зависимости: номер — продолжить включение, иначе — отказ; ввода
    /// зерна — зерно новой игры, отказ — прежнее.
    fn dep_answer(&mut self, form: &mut Form, res: &mut Res, a: mv_proto::ScriptAnswer) {
        let id = self.dep_win.take().map(|w| w.id);
        if id == Some(PILOT_ID) {
            let n = match a {
                mv_proto::ScriptAnswer::Number(n) => usize::try_from(n).ok(),
                _ => None,
            };
            if let Some((path, names)) = self.whose.take()
                && let Some(pilot) = n.and_then(|n| names.get(n))
            {
                self.launch_saved(res, form.size, path, pilot.clone());
            }
            return;
        }
        if id == Some(SEED_ID) {
            if let mv_proto::ScriptAnswer::Text(t) = a {
                let s = crate::cheat::seed(&t);
                self.seed = Some(s);
                println!("зерно генерации: {s}");
            }
            return;
        }
        let (Some(f), Some(m)) = (self.sub.as_mut(), self.mods.as_mut()) else {
            return;
        };
        let out = match a {
            mv_proto::ScriptAnswer::Number(n) => {
                usize::try_from(n).ok().and_then(|n| m.dep_pick(f, n))
            }
            _ => {
                m.dep_cancel();
                None
            }
        };
        self.mods_out(form, res, out);
    }

    /// Середина видимого узла `name` в окне-вопросе, затем в открытом разделе (шаг `tap:` без рук); `None` — нет.
    pub fn node_center(&self, name: &str) -> Option<(i32, i32)> {
        if let Some(part) = name.strip_prefix("badge:") {
            return self
                .badge
                .as_ref()
                .filter(|_| self.badge_live())
                .and_then(|b| b.point(part));
        }
        let forms = [self.msg.as_ref().map(|m| &m.form), self.sub.as_ref()];
        forms.into_iter().flatten().find_map(|f| {
            let id = f.find(name)?;
            let c = f.nodes[id].clip;
            (c.w > 0 && c.h > 0).then_some((c.x + c.w / 2, c.y + c.h / 2))
        })
    }

    /// Лобби «ВОЙТИ» открыто — его состояние (для журнала шагов).
    pub fn party_state(&self) -> Option<String> {
        let p = self.party.as_ref()?;
        Some(format!("{}; {}", p.state(), p.chat.state()))
    }

    /// Сообщение с одной кнопкой поверх меню (например, сейв не загрузился).
    /// Открыть экран выбора арен.
    pub fn open_arcade(&mut self, form: &mut Form, res: &mut Res) {
        self.press(form, res, "LoadAB", 0);
    }

    /// После конца игры: «Рекорды»; `about` — сперва «Об авторах» с возвратом в «Рекорды».
    pub fn open_after_end(&mut self, form: &mut Form, res: &mut Res, about: bool) {
        if about {
            self.press(form, res, "About", 0);
            self.about_score = self.about.is_some();
        } else {
            self.press(form, res, "Score", 0);
        }
    }

    /// Выход из «Об авторах»: в меню, а после конца игры — в «Рекорды».
    fn about_exit(&mut self, form: &mut Form, res: &mut Res) {
        self.close_sub(form);
        if std::mem::take(&mut self.about_score) {
            self.press(form, res, "Score", 0);
        }
    }

    pub fn notice(&mut self, form: &mut Form, res: &mut Res, text: &str) {
        self.msg = MsgBox::open(res, form.size, text, Icon::Info, false, true);
        if self.msg.is_some() {
            self.ask = Ask::Notice;
        }
    }

    pub fn notice_error(&mut self, form: &mut Form, res: &mut Res, text: &str) {
        if mv_proto::host_is_newer(text) {
            self.refusal = Some((text.to_string(), std::time::Instant::now()));
            return;
        }
        self.error_box(res, form.size, text);
    }

    fn error_box(&mut self, res: &mut Res, size: (i32, i32), text: &str) {
        let text = super::msgbox::error_text(text, None);
        self.msg = MsgBox::open(res, size, &text, Icon::Error, false, false);
        if self.msg.is_some() {
            self.ask = Ask::Notice;
        }
    }
}

/// Рейнджер загрузки партии с игроками `names`: первый из своих имён `mine`, который в ней есть; один игрок или имён нет
/// (одиночная игра, чужое сохранение) — пилот шапки `head`; среди нескольких своего нет — `None`: спросить. Пилот шапки
/// тут — первый игрок партии, то есть чаще всего чужой.
fn own_pilot(names: &[String], head: &str, mine: &[&str]) -> Option<String> {
    let own = (mine.iter().map(|m| m.trim())).find(|m| names.iter().any(|n| n == m));
    match own {
        Some(m) => Some(m.to_string()),
        None if names.len() < 2 => Some(head.to_string()),
        None => None,
    }
}

/// Столько отказ сервера, который новее, ждёт проверки обновления; дольше — показать его самого.
const REFUSAL_WAIT: std::time::Duration = std::time::Duration::from_secs(6);

fn add_join(form: &mut Form, res: &mut Res) {
    const STEP: i32 = 50;
    let Some(load) = form.find("Load") else {
        return;
    };
    if form.find("Join").is_some() {
        return;
    }
    let Some(ims) = super::menu_word::compose(&|k| res.rgba(k), "ВОЙТИ") else {
        eprintln!("главное меню: слово «ВОЙТИ» не собралось — пункта нет");
        return;
    };
    for (s, im) in super::menu_word::STATES.iter().zip(ims) {
        res.insert_rgba(&format!("Mv.Menu.Join{s}"), im);
    }
    let src = form.nodes[load].clone();
    let Some(parent) = src.parent else { return };
    for c in form.nodes[parent].children.clone() {
        let n = &mut form.nodes[c];
        if c != load && n.kind == src.kind && n.pos.0 == src.pos.0 && n.pos.1 > src.pos.1 {
            n.pos.1 += STEP;
            n.depth = n.depth.max(48.0);
        }
    }
    let r = crate::forms::Rect::new(src.pos.0, src.pos.1 + STEP, src.size.0, src.size.1);
    let id = form.add_child(parent, src.kind, r, 48.0);
    let n = &mut form.nodes[id];
    n.name = "Join".into();
    n.sme = src.sme;
    n.p = src.p.clone();
    n.p.remove("Pos");
    for (k, s) in [
        ("ImageNormal", 'N'),
        ("ImageNormalA", 'A'),
        ("ImageDown", 'D'),
    ] {
        n.p.insert(k.into(), format!("GI,Mv.Menu.Join{s}"));
    }
    n.p.insert("Name".into(), "Join".into());
    if let (Some(new), Some(ims)) = (
        form.find("New"),
        super::menu_word::compose(&|k| res.rgba(k), "СОЗДАТЬ"),
    ) {
        for (s, im) in super::menu_word::STATES.iter().zip(ims) {
            res.insert_rgba(&format!("Mv.Menu.New{s}"), im);
        }
        for (k, s) in [
            ("ImageNormal", 'N'),
            ("ImageNormalA", 'A'),
            ("ImageDown", 'D'),
        ] {
            form.nodes[new]
                .p
                .insert(k.into(), format!("GI,Mv.Menu.New{s}"));
        }
    }
    form.relayout();
}

/// Кнопки, которые закрывают раздел без своего кода. Все десять разделов [`SECTIONS`] свой код имеют; это запасной путь на случай формы раздела, которую меню не знает.
fn closes(name: &str) -> bool {
    matches!(
        name,
        "Close"
            | "ButClose"
            | "ButExit"
            | "Exit"
            | "Cancel"
            | "ButCancel"
            | "Back"
            | "ButBack"
            | "ButtonExit"
    )
}

fn bundled_manual(path: &str) -> bool {
    path.replace('\\', "/")
        .eq_ignore_ascii_case("Mods/Tweaks/ModsManual/DATA/indexR.html")
}

fn manual_address(line: &str) -> Option<&str> {
    let call = line
        .trim()
        .trim_end_matches(';')
        .trim_end()
        .strip_prefix("OpenExternalLink")?
        .trim();
    let arg = call.strip_prefix('(')?.strip_suffix(')')?.trim();
    let quote = arg.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let path = arg.strip_prefix(quote)?.strip_suffix(quote)?;
    (!path.is_empty() && !path.contains(quote) && !path.chars().any(char::is_control))
        .then_some(path)
}

fn take_clicks(f: &mut Form) -> Vec<String> {
    let mut out = Vec::new();
    f.events.retain(|e| match e {
        Event::Click(n) => {
            out.push(n.clone());
            false
        }
        Event::Sound(_) => true,
    });
    out
}

fn take_sounds(f: &mut Form) -> Vec<String> {
    let mut out = Vec::new();
    f.events.retain(|e| match e {
        Event::Sound(s) => {
            out.push(s.clone());
            false
        }
        Event::Click(_) => true,
    });
    out
}
