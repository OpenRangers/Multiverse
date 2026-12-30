//! Режим показа экрана игры без сервера: `mv-client --form <экран>`. Экран строится из дерева
//! `ML` копии игры и показывается как есть; щелчки по кнопкам — в журнал и на консоль.

use crate::audio::Audio;
use crate::forms::{Event, Form, build, res::Res};
use crate::gfx::{Draw, Gfx};
use crate::screens::bug_report::Layer;
use crate::screens::intro::Intro;
use crate::screens::main_menu::Launch;
use crate::screens::main_menu::MainMenu;
use std::path::Path;
use std::time::Instant;

/// Группа петли помех превью сейва `Sound.SaveLoadLoop`.
pub const SAVE_LOOP_GROUP: u32 = 900_101;

pub struct FormView {
    form: Form,
    res: Res,
    audio: Audio,
    start: Instant,
    frames: u32,
    /// Ключ подсказки под мышью: текст — в строку подсказки нижней панели `PM_Help`.
    help: Option<String>,
    /// Главное меню: фон, корабль, кнопки, разделы.
    menu: Option<MainMenu>,
    /// Заставки при запуске — до меню.
    intro: Option<Intro>,
    /// Музыка меню выключена на время планетарного боя.
    robot_quiet: bool,
    /// Экран загрузки `ML.Load` перезапуска сессии: пока идёт,
    /// меню не видно и мышь с клавишами не действуют.
    reload: Option<(Form, crate::screens::jump::Jump)>,
    /// Петля помех превью сейва звучит.
    save_loop: bool,
    /// Прохождение и шаг музыки и звуков квеста из меню, уже сыгранный (`QuestScreen::run`, `cue`); `None` — квеста на
    /// экране нет.
    quest_cue: Option<(u32, u32)>,
    /// В прошлом кадре был открыт корень меню: выход в него снова ставит `Base`.
    at_root: bool,
    /// Открыт раздел без своей музыки ([`no_music`]).
    no_music: bool,
    /// Отчёт об ошибке: язычок и окно поверх главного меню и его разделов.
    bug: Layer,
    announce: crate::screens::announce::Layer,
    mouse: (i32, i32),
}

/// Разделы меню без своей музыки.
fn no_music(screen: &str) -> bool {
    matches!(
        screen,
        "LoadQuest" | "LoadRobot" | "LoadAB" | "SaveManager" | "Achievements"
    )
}

/// Что с музыкой меню в этом кадре.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuMusic {
    Keep,
    /// Затихнуть: начался планетарный бой.
    Quiet,
    /// Выбор `Base`: открылось главное меню.
    Base,
}

/// Корень меню открыт и планетарный бой идёт — в прошлом кадре и сейчас. После боя тишина стоит, пока не откроется
/// корень; бой, начатый при открытом корне (лаунчер), кончился — музыка сразу.
fn menu_music(root: (bool, bool), run: (bool, bool)) -> MenuMusic {
    match (run, root) {
        ((false, true), _) => MenuMusic::Quiet,
        ((true, false), (_, true)) | ((false, false), (false, true)) => MenuMusic::Base,
        _ => MenuMusic::Keep,
    }
}

impl FormView {
    pub fn open(
        vfs: mv_data::Vfs,
        dir: &Path,
        lang: &str,
        screen: &str,
        size: (i32, i32),
        audio: Audio,
        demo: bool,
    ) -> anyhow::Result<Self> {
        let db = crate::assets::GfxDb::load(dir, lang)
            .ok_or_else(|| anyhow::anyhow!("конфигурация игры CFG\\*.dat не прочитана"))?;
        let cfg = db.cfg;
        let mut res = Res::new(cfg.clone(), vfs.clone(), vfs);
        // Окно-сообщение блока в `ML` не имеет — строится кодом: пример — вопрос о покупке.
        if screen == "MessageBox" {
            use crate::screens::msgbox::{Icon, MsgBox};
            let text =
                "Вы желаете приобрести Нырковый двигатель за <color=255,240,100>400</color> cr?";
            let m = MsgBox::open(&mut res, size, text, Icon::Question, true, false)
                .ok_or_else(|| anyhow::anyhow!("нет шрифта Font.2Normal"))?;
            return Ok(Self {
                form: m.form,
                res,
                audio,
                start: Instant::now(),
                frames: 0,
                help: None,
                menu: None,
                intro: None,
                robot_quiet: false,
                reload: None,
                save_loop: false,
                quest_cue: None,
                at_root: true,
                no_music: false,
                bug: Layer::default(),
                announce: Default::default(),
                mouse: (0, 0),
            });
        }
        // Перелёт и загрузка сейва с образцом (`--demo`): панель загрузки, прогресс 40 % и 25 %.
        if demo && (screen == "Jump" || screen == "GameLoad") {
            // Вид фона: у перелёта — группа 1 (вид 3), у загрузки сейва — группа 0 (вид 1).
            let (group, step) = if screen == "Jump" {
                (1, 0.008)
            } else {
                (0, crate::screens::jump::STEP_LOAD)
            };
            let (mut f, mut j) =
                crate::screens::jump::open_screen(&mut res, size, group, 0, screen, step)
                    .ok_or_else(|| anyhow::anyhow!("нет экрана ML.{screen}"))?;
            j.tick(&mut f, &mut res, 0, true);
            j.tick(&mut f, &mut res, 1000, true);
            return Ok(Self {
                form: f,
                res,
                audio,
                start: Instant::now(),
                frames: 0,
                help: None,
                menu: None,
                intro: None,
                robot_quiet: false,
                reload: None,
                save_loop: false,
                quest_cue: None,
                at_root: true,
                no_music: false,
                bug: Layer::default(),
                announce: Default::default(),
                mouse: (0, 0),
            });
        }
        // Экран гибели с образцом (`--demo`): имя, раса, дата; текст — на месте остановки. `GameEnd<n>` — конец игры с
        // причиной `n` (протокол 46: 4 — «обращение в Террон», 5…18 — финалы).
        if demo && let Some(rest) = screen.strip_prefix("GameEnd") {
            let end = rest
                .parse::<i32>()
                .ok()
                .map(|reason| mv_proto::GameEndInfo {
                    reason,
                    ..Default::default()
                });
            let (mut f, mut e) = crate::screens::game_end::open(
                &mut res,
                size,
                ("Рейнджер", ""),
                "Maloc",
                "1 января 3300",
                end.as_ref(),
                (0, false),
                &[],
                (0, 0),
            )
            .ok_or_else(|| anyhow::anyhow!("нет экрана ML.GameEnd"))?;
            e.tick(&mut f, &res, 0);
            e.tick(&mut f, &res, 60_000);
            return Ok(Self {
                form: f,
                res,
                audio,
                start: Instant::now(),
                frames: 0,
                help: None,
                menu: None,
                intro: None,
                robot_quiet: false,
                reload: None,
                save_loop: false,
                quest_cue: None,
                at_root: true,
                no_music: false,
                bug: Layer::default(),
                announce: Default::default(),
                mouse: (0, 0),
            });
        }
        let mut form =
            build::build(&cfg, screen).ok_or_else(|| anyhow::anyhow!("нет экрана ML.{screen}"))?;
        form.layout(size.0, size.1, &|k| res.frame(k));
        // Шторки перехода между экранами код экрана открывает после загрузки.
        form.set_active("PanelLoad", false);
        if demo && screen == "GoodsShop" {
            let v = crate::screens::trade_form::demo();
            crate::screens::trade_form::fill(&mut form, &v, &|k| res.frame(k));
        }
        if demo && screen == "EquipmentShop" {
            use crate::screens::shop_form;
            let v = shop_form::demo();
            shop_form::planet_mode(&mut form, &v);
            shop_form::ShopGrid::default().build(&mut form, &v, &|k| res.frame(k).is_some());
            form.set_text("PM_Money", &v.money.to_string());
            form.set_text("PM_FreeSpace", &v.free.to_string());
        }
        // Разговор на станции с образцом (`--demo`): центр рейнджеров; владелец — `MV_DEMO_OWNER` (номер в таблице
        // владельцев, по умолчанию 2 — люди), вид — `MV_DEMO_KIND` (`RC`, `WB`, `PB`…). Для снимков портретов и фона.
        if demo && screen == "RuinsTalk" {
            use crate::screens::station;
            let env = |k: &str| std::env::var(k).ok();
            let v = station::TalkView {
                kind: env("MV_DEMO_KIND").unwrap_or_else(|| "RC".into()),
                owner: env("MV_DEMO_OWNER")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(2),
                special: None,
                text: "Здравствуй, рейнджер. Чем может помочь центр?".into(),
                answers: vec![
                    (1, "- Сдать узлы".into(), false),
                    (2, "- Модуль".into(), true),
                    (9, "- Пока".into(), false),
                ],
                background: None,
                table2: false,
            };
            let font = res.font(crate::screens::settings::dialog_font());
            station::fill(&mut form, &v, &|k| res.path(k).is_some(), font.as_deref());
            form.relayout();
        }
        let menu = (screen == "MainForm").then(|| {
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64);
            let cnt = crate::screens::main_menu::load_counters(&res.cfg.lang, dir);
            audio.menu(crate::screens::main_menu::music(&res.cfg.main));
            audio.mood(crate::audio::Mood::Menu);
            let mut m = MainMenu::open(&mut form, &mut res, seed, &cnt);
            m.game = Some((dir.to_path_buf(), lang.to_string()));
            for s in crate::screens::main_menu::SECTIONS {
                if let Some(mut f) = build::build(&cfg, s) {
                    // Большие фоны готовятся сразу под экран.
                    f.size = form.size;
                    res.preload(&f);
                }
            }
            m
        });
        res.preload(&form);
        Ok(Self {
            form,
            res,
            audio,
            start: Instant::now(),
            frames: 0,
            help: None,
            menu,
            intro: None,
            robot_quiet: false,
            reload: None,
            save_loop: false,
            quest_cue: None,
            at_root: true,
            no_music: false,
            bug: Layer::default(),
            announce: Default::default(),
            mouse: (0, 0),
        })
    }

    /// Кадр: картинки, рисование, события формы (звуки — в звук, щелчки — на консоль).
    pub fn draw(&mut self, gfx: &mut Gfx) -> Vec<Draw> {
        self.res.take_loaded(gfx);
        let (w, h) = gfx.size();
        let size = (w as i32, h as i32);
        let resized = size != self.form.size && w >= 1024.0 && h >= 600.0;
        if resized && self.menu.is_none() {
            let res = &self.res;
            self.form.layout(size.0, size.1, &|k| res.frame(k));
        }
        let help = self.form.help_key();
        if help != self.help {
            let text = self.form.help_text(&self.res.cfg).unwrap_or_default();
            self.form.set_text("PM_Help", &text);
            self.help = help;
        }
        let now = self.now();
        if let Some((f, j)) = self.reload.as_mut() {
            j.tick(f, &mut self.res, now, false);
            let out = f.draw(&mut self.res, gfx, now);
            if j.done {
                self.reload = None;
            }
            self.frames += 1;
            return out;
        }
        if let Some(i) = self.intro.as_mut() {
            let out = i.draw(&self.res, gfx, (w as i32, h as i32), now);
            if let Some(cue) = i.take_cue() {
                let path = cue.and_then(|cat| {
                    crate::screens::main_menu::music_of(&self.res.cfg.main, &cat)
                        .into_iter()
                        .next()
                        .map(|m| m.1)
                });
                self.audio.track(path);
            }
            if !i.done {
                self.frames += 1;
                return out;
            }
            // Заставки кончились: меню открывается с этого кадра (фон и корабль — с начала).
            self.intro = None;
            // Меню могло открыться сразу в списке боёв — у него своей музыки нет.
            if self.at_root {
                self.audio.mood(crate::audio::Mood::Menu);
            }
            self.start = Instant::now();
        }
        // Окно вышло не того размера, под который меню собрано (монитор не умеет разрешения из настроек): меню — заново
        // под настоящий размер. Под открытым разделом — когда его закроют.
        if resized && let Some(m) = self.menu.as_mut().filter(|m| m.at_root()) {
            m.resized(&mut self.form, &mut self.res, gfx, size);
            self.help = None;
        }
        let now = self.now();
        let mut out = match self.menu.as_mut() {
            Some(m) => {
                let out = m.draw(&mut self.form, &mut self.res, gfx, now);
                // Пока идёт планетарный бой (свой процесс со своей музыкой), меню молчит, и в списке после боя — тоже. `Base` ставит главное меню — каждый раз, как открылось.
                let (root, run) = (m.at_root(), m.robot_running());
                let main = &self.res.cfg.main;
                match menu_music((self.at_root, root), (self.robot_quiet, run)) {
                    MenuMusic::Keep => {}
                    MenuMusic::Quiet => self.audio.mood(crate::audio::Mood::Silent),
                    MenuMusic::Base => {
                        self.audio.menu(crate::screens::main_menu::music(main));
                        self.audio.mood(crate::audio::Mood::Menu);
                    }
                }
                (self.at_root, self.robot_quiet) = (root, run);
                // Списки боёв и квестов, сейвы, достижения: звучащая
                // доигрывает, дальше — тишина.
                let own = !root && m.sub_screen().is_some_and(no_music);
                if own && !self.no_music {
                    self.audio.after_quest(None);
                }
                self.no_music = own;
                for s in std::mem::take(&mut m.sounds) {
                    self.form.events.push(Event::Sound(s));
                }
                // Квест из меню: открылся — `Quest`, событие с музыкой — одна дорожка его категории; после
                // победы, поражения и гибели дорожка доигрывает, после выхода через вопрос затихает,
                // дальше в списке квестов тишина.
                let music = crate::screens::settings::live().music_planet;
                let left = std::mem::take(&mut m.quest_left);
                match m.quest_screen() {
                    Some(q) => {
                        let (open, event) = crate::audio::quest_step(self.quest_cue, q);
                        self.quest_cue = Some((q.run, q.cue));
                        if open {
                            if music {
                                self.audio
                                    .menu(crate::screens::main_menu::music_of(main, "Quest"));
                                self.audio.mood(crate::audio::Mood::Menu);
                            } else {
                                self.audio.mood(crate::audio::Mood::Silent);
                            }
                        }
                        if event {
                            if let Some(c) = q.music.as_ref().filter(|_| music) {
                                self.audio
                                    .event(crate::screens::main_menu::music_of(main, c));
                            }
                            for s in &q.sounds {
                                self.form.events.push(Event::Sound(format!("Sound.{s}")));
                            }
                        }
                    }
                    None => {
                        if self.quest_cue.take().is_some() {
                            // Квест закрылся в корень меню — `Base` уже поставлена выше.
                            if !root {
                                self.audio.menu_quest_closed(left);
                            }
                        }
                    }
                }
                // Петля помех превью сейва: громко, пока превью не показано.
                let lp = m.save_loop();
                if lp != self.save_loop {
                    self.save_loop = lp;
                    let path = lp.then(|| self.res.path("Sound.SaveLoadLoop")).flatten();
                    self.audio.loop_set(SAVE_LOOP_GROUP, path, 1.0);
                }
                out
            }
            None => self.form.draw(&mut self.res, gfx, now),
        };
        for e in std::mem::take(&mut self.form.events) {
            match e {
                Event::Click(name) => println!("щелчок по {name}"),
                Event::Sound(key) => {
                    if let Some(p) = self.res.path(&key) {
                        self.audio.play(&p);
                    }
                }
            }
        }
        self.draw_bug(gfx, &mut out);
        self.frames += 1;
        out
    }

    /// Отчёт об ошибке поверх меню: партии нет — отчёт уходит без сохранения.
    fn draw_bug(&mut self, gfx: &mut Gfx, out: &mut Vec<Draw>) {
        if self.menu.is_none() {
            return;
        }
        (self.announce).draw(gfx, out, crate::screens::announce::Place::Menu);
        let res = &self.res;
        for a in self.bug.step(gfx, &|p: &str| res.read_path(p)) {
            self.bug_act(Some(a));
        }
        self.bug.draw(gfx, out, true);
    }

    fn bug_act(&mut self, a: Option<crate::screens::bug_report::Act>) {
        let (Some(a), Some(m)) = (a, self.menu.as_ref()) else {
            return;
        };
        let place = format!(
            "{} · главное меню, экран {}",
            crate::profile::name(),
            m.sub_screen().unwrap_or("MainForm")
        );
        let size = (self.form.size.0 as f32, self.form.size.1 as f32);
        let said = self
            .bug
            .act(a, || crate::screens::bug_report::meta(&place, size), None);
        println!("{said}");
    }

    /// Меню на экране (не заставка и не экран загрузки) — язычок и окно отчёта берут мышь первыми.
    fn bug_live(&self) -> bool {
        self.menu.is_some() && self.intro.is_none() && self.reload.is_none()
    }

    fn bug_geom(&self) -> crate::screens::bug_report::Geom {
        self.bug.lay.geom(self.form.size.0, self.form.size.1)
    }

    /// Клавиша — окну отчёта (открытое забирает все) или `Ctrl+F10`: открыть его.
    pub(crate) fn bug_key(&mut self, k: &winit::keyboard::Key, ctrl: bool) -> bool {
        use winit::keyboard::{Key, NamedKey};
        if !self.bug_live() {
            return false;
        }
        let act = match self.bug.key(k, ctrl, Instant::now()) {
            Some(a) => a,
            None if ctrl && matches!(k, Key::Named(NamedKey::F10)) => self.bug.start(),
            None => return false,
        };
        self.bug_act(act);
        true
    }

    pub(crate) fn shared_res(&self) -> Res {
        self.res.shared()
    }

    pub(crate) fn suspend_for_arcade(&mut self, paused: bool) {
        // После боя в списке — тишина до выхода в главное меню.
        if paused {
            self.audio.mood(crate::audio::Mood::Silent);
        }
        self.form.drop_hover();
    }

    pub(crate) fn into_game_audio(self) -> Audio {
        if self.save_loop {
            self.audio.loop_set(SAVE_LOOP_GROUP, None, 1.0);
        }
        self.audio.mood(crate::audio::Mood::Silent);
        self.audio
    }

    pub(crate) fn next_tick(&self) -> Option<Instant> {
        if !self.settled() || self.intro.is_some() || self.reload.is_some() || self.bug.busy() {
            return None;
        }
        let now = self.now();
        Some(
            self.start
                + std::time::Duration::from_millis(now + self.menu.as_ref()?.next_tick(now)?),
        )
    }

    pub(crate) fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// «Загрузить» в главном меню выбрал сейв: запуск партии — владельцу окна.
    pub fn take_launch(&mut self) -> Option<Launch> {
        self.menu.as_mut().and_then(|m| m.launch.take())
    }

    /// Настройки просят перезапуск сессии: меню открывается заново (владелец окна) с экраном загрузки.
    pub fn take_restart(&mut self) -> bool {
        self.menu
            .as_mut()
            .is_some_and(|m| std::mem::take(&mut m.restart))
    }

    /// Экран загрузки перезапуска: фон 1, рост полосы — 5 % за 20 мс.
    pub fn start_reload(&mut self) {
        self.reload =
            crate::screens::jump::open_screen(&mut self.res, self.form.size, 0, 0, "Load", 0.05);
    }

    /// Сообщение поверх главного меню (сейв не загрузился и т. п.).
    /// Открыть экран выбора арен поверх главного меню (возврат из аркадного боя): после боя — тишина.
    pub fn open_arcade(&mut self) {
        if let Some(m) = self.menu.as_mut() {
            m.open_arcade(&mut self.form, &mut self.res);
            self.at_root = false;
            self.audio.mood(crate::audio::Mood::Silent);
        }
    }

    /// Лобби партий после перезапуска на модах партии.
    pub fn open_rejoin(&mut self) {
        if let Some(m) = self.menu.as_mut() {
            m.open_rejoin(&mut self.form, &mut self.res);
            self.at_root = false;
        }
    }

    /// Лобби боя арены со связью `link`: экран арен, на нём лобби.
    pub fn open_arena(&mut self, link: crate::arena_link::ArenaLink) {
        if let Some(m) = self.menu.as_mut() {
            m.open_arcade(&mut self.form, &mut self.res);
            m.open_arena(&mut self.form, &mut self.res, Some(link));
            self.at_root = false;
            self.audio.mood(crate::audio::Mood::Silent);
        }
    }

    /// Бой арены начался в лобби: связь и описание.
    pub fn take_arena(
        &mut self,
    ) -> Option<(crate::arena_link::ArenaLink, Box<mv_proto::ArenaStart>)> {
        self.menu.as_mut().and_then(|m| m.arena_go.take())
    }

    /// Условие шага без рук `until:<…>` (лобби арены).
    pub fn until(&self, cond: &str) -> bool {
        self.menu.as_ref().is_some_and(|m| m.arena_until(cond))
    }

    /// После конца игры: «Рекорды»; `about` — сперва «Об авторах», выход из них — в «Рекорды».
    pub fn open_after_end(&mut self, about: bool) {
        if let Some(m) = self.menu.as_mut() {
            m.open_after_end(&mut self.form, &mut self.res, about);
        }
    }

    /// Ошибка окном игры: все сообщения меню после игры — ошибки.
    pub fn notice_error(&mut self, text: &str) {
        if let Some(m) = self.menu.as_mut() {
            m.notice_error(&mut self.form, &mut self.res, text);
        }
    }

    /// Заставки перед меню: пока идут — тишина.
    pub fn start_intro(&mut self) {
        let items = crate::screens::intro::items(&self.res.cfg.main);
        if items.is_empty() {
            return;
        }
        self.audio.mood(crate::audio::Mood::Silent);
        self.intro = Some(Intro::new(items));
    }

    pub(crate) fn mouse_move(&mut self, x: i32, y: i32) {
        self.mouse = (x, y);
        if self.bug_live() {
            let g = self.bug_geom();
            self.bug.hover(&g, x, y, true);
            if self.bug.modal() {
                return;
            }
            self.announce.hover(x, y);
        }
        match self.menu.as_mut() {
            Some(m) => m.mouse_move(&mut self.form, x, y),
            None => self.form.mouse_move(x, y),
        }
    }

    pub(crate) fn mouse_down(&mut self) {
        if self.intro.is_some() || self.reload.is_some() {
            return;
        }
        if self.bug_live() {
            let g = self.bug_geom();
            let (x, y) = self.mouse;
            if self.bug.mouse_down(&g, x, y, true) || self.announce.mouse_down(x, y) {
                return;
            }
        }
        match self.menu.as_mut() {
            Some(m) => m.mouse_down(&mut self.form, &mut self.res),
            None => self.form.mouse_down(),
        }
    }

    /// Окно потеряло фокус: взятые мышью ползунки отпущены, щелчка нет.
    pub(crate) fn release_mouse(&mut self) {
        if let Some(m) = self.menu.as_mut() {
            m.release_mouse();
        }
    }

    pub(crate) fn mouse_up(&mut self) {
        // Заставка: щелчок — следующая.
        if let Some(i) = self.intro.as_mut() {
            i.next();
            return;
        }
        if self.reload.is_some() {
            return;
        }
        if self.bug_live() {
            let g = self.bug_geom();
            let (taken, act) = self
                .bug
                .mouse_up(&g, self.mouse.0, self.mouse.1, Instant::now());
            self.bug_act(act);
            if taken || self.announce.mouse_up(self.mouse.0, self.mouse.1) {
                return;
            }
        }
        let now = self.now();
        match self.menu.as_mut() {
            Some(m) => m.mouse_up(&mut self.form, &mut self.res, now),
            None => self.form.mouse_up(),
        }
    }

    pub(crate) fn key(&mut self, code: &str, text: &str, mods: bool) {
        // Заставка: `Esc` — все оставшиеся, любая другая клавиша — следующая.
        if let Some(i) = self.intro.as_mut() {
            if code == "Escape" {
                i.finish();
            } else {
                i.next();
            }
            return;
        }
        if self.reload.is_some() || self.bug.modal() {
            return;
        }
        let now = self.now();
        if let Some(m) = self.menu.as_mut() {
            m.key(&mut self.form, &mut self.res, code, text, mods, now);
        }
    }

    /// Нажатие при зажатых `Ctrl` и `Shift` — в набор чит-кода, после экрана.
    pub(crate) fn cheat_key(&mut self, code: &str) {
        if self.intro.is_some() || self.reload.is_some() || self.bug.modal() {
            return;
        }
        if let Some(m) = self.menu.as_mut() {
            m.cheat_key(&mut self.res, self.form.size, code);
        }
    }

    /// Зажаты ли `Ctrl` и `Shift` — перед нажатием мыши и клавишей.
    pub(crate) fn set_mods(&mut self, ctrl: bool, shift: bool) {
        if let Some(m) = self.menu.as_mut() {
            (m.ctrl, m.shift) = (ctrl, shift);
        }
    }

    pub(crate) fn wheel(&mut self, lines: i32) {
        if self.bug.wheel(lines as f32) {
            return;
        }
        if let Some(m) = self.menu.as_mut() {
            m.wheel(lines);
        }
    }

    /// Шаг без рук (`--form-steps`): без окна и в окне главного меню.
    pub(crate) fn step(&mut self, s: &str, wait: &mut Option<Instant>) {
        // Чит-код (`SEED`): каждая буква — экрану, потом в набор, как нажатие в окне.
        if let Some(word) = crate::cheat::step_word(s) {
            self.set_mods(true, true);
            for (code, text) in crate::cheat::keys(word) {
                self.key(&code, &text, true);
                self.cheat_key(&code);
            }
            self.set_mods(false, false);
            return;
        }
        let p: Vec<&str> = s.split(':').collect();
        let xy = |i: usize| p.get(i).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        match p[0] {
            // `key:KeyA:ctrl` — с зажатым модификатором (окно модов, `Ctrl+A`).
            "key" => {
                let ctrl = p.get(2).is_some_and(|m| *m == "ctrl");
                self.set_mods(ctrl, false);
                self.key(p.get(1).copied().unwrap_or(""), "", ctrl);
                self.set_mods(false, false);
            }
            "move" => self.mouse_move(xy(1), xy(2)),
            // Отчёт об ошибке: `bug:open`, `bug:type:<текст>`, `bug:send`.
            "bug" => {
                use winit::keyboard::{Key, NamedKey};
                match p.get(1).copied() {
                    Some("open") => {
                        self.bug_key(&Key::Named(NamedKey::F10), true);
                    }
                    Some("type") => self.bug.type_text(&p[2..].join(":")),
                    Some("send") => {
                        self.bug_key(&Key::Named(NamedKey::Enter), true);
                    }
                    _ => eprintln!("шаг не понят: {s}"),
                }
            }
            "wheel" => self.wheel(xy(1)),
            // Ввод текста (поле имени новой игры): `text:Греф`.
            "text" => self.key("", p.get(1).copied().unwrap_or(""), false),
            "click" => {
                self.mouse_move(xy(1), xy(2));
                self.mouse_down();
                self.mouse_up();
            }
            // Щелчок по середине узла по имени (окно-вопрос, раздел, затем меню): `tap:MvUpdateCheck`.
            // Виджет игрока: `tap:badge:portrait`, `tap:badge:name`, `tap:badge:tab`, `tap:badge:tile:People03`.
            "tap" => {
                let name = &p[1..].join(":");
                let at = self
                    .menu
                    .as_ref()
                    .and_then(|m| m.node_center(name))
                    .or_else(|| {
                        let id = self.form.find(name)?;
                        let c = self.form.nodes[id].clip;
                        (c.w > 0 && c.h > 0).then_some((c.x + c.w / 2, c.y + c.h / 2))
                    });
                match at {
                    Some((x, y)) => {
                        self.mouse_move(x, y);
                        self.mouse_down();
                        self.mouse_up();
                    }
                    None => eprintln!("шаг {s}: узла нет на экране"),
                }
            }
            "wait" => {
                *wait =
                    Some(Instant::now() + std::time::Duration::from_millis(xy(1).max(0) as u64));
            }
            // Голос за первый доступный ответ квеста комнаты.
            "vote" => {
                if let Some(m) = self.menu.as_mut() {
                    m.vote_first();
                }
            }
            _ => eprintln!("шаг не понят: {s}"),
        }
    }

    /// Состояние для журнала шагов.
    pub(crate) fn state(&self) -> String {
        if let Some(i) = &self.intro {
            return format!("заставка {}", i.current().unwrap_or("—"));
        }
        if let Some(q) = self.menu.as_ref().and_then(|m| m.quest_state()) {
            return q;
        }
        match &self.menu {
            Some(m) => format!(
                "раздел {}{}, вопрос {}, выход {}",
                m.sub_screen().unwrap_or("—"),
                m.quest_selected()
                    .map(|q| format!(" (квест {q})"))
                    .or_else(|| m.battle_selected().map(|b| format!(" ({b})")))
                    .or_else(|| m.newgame_state().map(|g| format!(" ({g})")))
                    .or_else(|| m.save_selected().map(|g| format!(" ({g})")))
                    .or_else(|| m.settings_state().map(|g| format!(" ({g})")))
                    .or_else(|| m.mods_state().map(|g| format!(" ({g})")))
                    .or_else(|| m.mp_state().map(|g| format!(" ({g})")))
                    .or_else(|| m.arena_state().map(|g| format!(" ({g})")))
                    .or_else(|| m.tq_state().map(|g| format!(" ({g})")))
                    .or_else(|| m.party_state().map(|g| format!(" ({g})")))
                    .or_else(|| m.badge_state().map(|g| format!(" ({g})")))
                    .unwrap_or_default(),
                if m.asking() { "да" } else { "нет" },
                if m.quit { "да" } else { "нет" }
            ),
            None => format!(
                "под мышью {:?}",
                self.form.hover.map(|h| &self.form.nodes[h].name)
            ),
        }
    }

    /// Программа завершается («Выход» → «да» в главном меню).
    pub(crate) fn quit(&self) -> bool {
        self.menu.as_ref().is_some_and(|m| m.quit)
    }

    /// Все запрошенные картинки загружены (после пары кадров: первый кадр только заказывает).
    pub fn settled(&self) -> bool {
        self.frames > 2 && self.res.settled()
    }

    /// Держать прежний кадр: картинки нового экрана ещё грузятся ([`Res::holding`]).
    pub fn hold_frame(&self) -> bool {
        self.res.holding()
    }

    /// Ключи, которых нет в CacheData или в пакетах.
    pub fn missing(&self) -> usize {
        self.res.missing.len()
    }
}

/// Без окна: кадры до загрузки всех картинок, затем снимок `shot` (не дольше 20 с ожидания). «Загрузить» в главном
/// меню на одном из шагов — сразу запуск партии (остальные шаги и снимок — уже игре).
pub fn run_headless(
    view: &mut FormView,
    gfx: &mut Gfx,
    shot: Option<&Path>,
    steps: &[String],
) -> anyhow::Result<Option<Launch>> {
    let t0 = Instant::now();
    let mut steps = steps.iter();
    let mut wait_until: Option<Instant> = None;
    // Шаг, после которого ждём картинки: сколько мс до последней (отклик кнопок меню).
    let mut loading: Option<Instant> = None;
    loop {
        let draws = view.draw(gfx);
        gfx.render(&draws);
        if view.settled() || t0.elapsed().as_secs() > 20 {
            if let Some(t) = loading.take() {
                println!(
                    "  картинки готовы через {:.0} мс",
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
            if wait_until.is_some_and(|w| Instant::now() < w) {
                std::thread::sleep(std::time::Duration::from_millis(16));
                continue;
            }
            wait_until = None;
            if let Some(s) = steps.next() {
                // Время шага и первого кадра после него.
                let t = Instant::now();
                match s.strip_prefix("shot:") {
                    // Снимок посреди шагов (как в окне): кадр как есть.
                    Some(p) => crate::save_png(gfx, &draws, Path::new(p)),
                    None => view.step(s, &mut wait_until),
                }
                let draws = view.draw(gfx);
                gfx.render(&draws);
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                println!("шаг {s}: {} ({ms:.0} мс)", view.state());
                if !view.res.settled() {
                    loading = Some(t);
                }
                if view.quit() {
                    return Ok(None);
                }
                if let Some(l) = view.take_launch() {
                    println!("запуск: {} (пилот «{}»)", l.describe(), l.pilot);
                    return Ok(Some(l));
                }
                continue;
            }
            if let Some(p) = shot {
                let im = gfx.render_image(&draws)?;
                gfx.bench(|g| view.draw(g));
                image::RgbaImage::from_raw(im.w, im.h, im.px)
                    .ok_or_else(|| anyhow::anyhow!("снимок: размер"))?
                    .save(p)?;
                println!(
                    "снимок {} (картинок не нашлось: {})",
                    p.display(),
                    view.missing()
                );
                let mut miss: Vec<&String> = view.res.missing.iter().collect();
                miss.sort();
                for k in miss {
                    println!("  нет картинки: {k}");
                }
            }
            if std::env::var_os("MV_FORM_RECTS").is_some() {
                for n in view.form.nodes.iter().filter(|n| !n.name.is_empty()) {
                    let r = n.rect;
                    println!(
                        "rect {} {} {} {} {} {}",
                        n.name, r.x, r.y, r.w, r.h, n.active as u8
                    );
                }
            }
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
}
