/// Строка журнала. Записать не вышло (на диске нет места) — строки нет: у стандартных `println!` и `eprintln!` это паника,
/// и клиент вылетал бы посреди партии.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn log_to(mut to: impl std::io::Write, line: std::fmt::Arguments<'_>) {
    let _ = to.write_fmt(format_args!("{line}\n"));
}

#[cfg(not(test))]
macro_rules! println {
    ($($t:tt)*) => { $crate::log_to(::std::io::stdout(), ::std::format_args!($($t)*)) };
}
#[cfg(not(test))]
macro_rules! eprintln {
    ($($t:tt)*) => { $crate::log_to(::std::io::stderr(), ::std::format_args!($($t)*)) };
}

mod arcade_view;
mod arena;
mod arena_link;
mod assets;
mod audio;
mod battle_screen;
mod cheat;
mod clipboard;
mod cursor;
mod display;
mod form_view;
mod forms;
mod game;
mod gfx;
mod hub_saves;
mod keys;
mod leaving;
mod matrixnet;
mod mod_util;
mod modsync;
mod net;
mod planets;
mod profile;
mod safe_file;
mod save_copy;
mod screens;
mod screenshot;
mod selfupdate;
mod text;
mod tq_link;
mod turn_bench;
mod video;
mod weapon_gfx;

use anyhow::Context;
use clap::Parser;
use screens::main_menu::{Launch, LaunchKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing_subscriber::util::SubscriberInitExt;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::{Window, WindowId};

#[derive(Parser)]
#[command(name = "mv-client", about = "Клиент Multiverse")]
struct Args {
    /// Видеодрайвер (по умолчанию из настроек). WARP рисует на процессоре.
    #[arg(long, value_enum)]
    gpu: Option<gfx::Driver>,
    /// Проверка возможностей старой видеокарты без изменения настроек графики.
    #[arg(long, value_enum, default_value = "normal")]
    gpu_limits: gfx::GpuLimits,
    /// Имя игрока (то же имя — тот же рейнджер при переподключении).
    #[arg(long)]
    name: Option<String>,
    /// Показать экран игры из дерева `ML` без сервера (`GoodsShop`, `Planet`…); с `--headless --shot` — снимок.
    #[arg(long)]
    form: Option<String>,
    /// С `--form GoodsShop`: заполнить экран примером данных (без сервера).
    #[arg(long)]
    demo: bool,
    /// С `--form … --headless`: шаги до снимка — `key:<клавиша>` (код winit: `KeyN`, `Escape`, `F3`), `click:x:y`,
    /// `move:x:y`, `wait:мс`, `tap:<имя узла>` (щелчок по середине узла окна-вопроса, раздела или меню), `cheat:<слово>`
    /// (набрать чит-код с `Ctrl` и `Shift`); после каждого — строка состояния на консоль (главное меню: раздел, вопрос,
    /// выход).
    /// В окне главного меню — те же шаги без рук и `shot:<файл>` (снимок окна), окно остаётся; `burst:<префикс>:<n>` — снимки n показанных кадров подряд.
    #[arg(long, value_delimiter = ',')]
    form_steps: Vec<String>,
    /// Без заставок при запуске (как `SkipIntro` в `CFG.TXT` обычной игры).
    #[arg(long)]
    skip_intro: bool,
    /// С `--form` в окне: закрыть окно через столько мс и напечатать частоту кадров (проверка без рук).
    #[arg(long)]
    quit_ms: Option<u64>,
    /// Проверка видеопамяти без рук: из главного меню загрузить этот сейв, через 12 с выйти в меню, и так
    /// `--cycles` раз; после каждого выхода — строка «видеокарта: экран закрыт…». Пилот — `--cycle-pilot`.
    #[arg(long)]
    cycle_sav: Option<PathBuf>,
    #[arg(long, default_value = "")]
    cycle_pilot: String,
    #[arg(long, requires = "cycle_sav")]
    cycle_landed: Option<PathBuf>,
    #[arg(long, default_value = "")]
    cycle_landed_pilot: String,
    #[arg(long, default_value_t = 20)]
    cycles: u32,
    /// Сразу «Войти» в партию хоста `адрес:порт` рейнджером `--name` (как окно «Присоединиться»; проверка
    /// переподключения гостя без рук).
    #[arg(long, requires = "name")]
    join: Option<String>,
    #[arg(long, default_value = "127.0.0.1:27215")]
    server: String,
    /// Папка установки игры (иначе — `MV_GAME_DIR`, `game.txt` рядом с программой или папка игры вокруг неё).
    #[arg(long)]
    game: Option<PathBuf>,
    /// Язык данных игры (`Rus`, `Eng`); без ключа — выбранный в настройках, иначе `Rus`.
    #[arg(long, default_value = "")]
    lang: String,
    /// Язык — из настроек, а не ключом: перезапуск меню читает его снова.
    #[arg(skip)]
    lang_own: bool,
    /// Журнал: свёртка проигрывания плёнки каждого дня.
    #[arg(long)]
    log: Option<PathBuf>,
    #[arg(long)]
    autoplay: Option<u32>,
    /// Снимок кадра в PNG после показа дня `--shot-day` (рендер в картинку, без захвата экрана).
    #[arg(long)]
    shot: Option<PathBuf>,
    #[arg(long, default_value_t = 0)]
    shot_day: u32,
    /// Снимок (`--shot`) — в первый показанный день, когда корабль стоит на планете с рынком; после снимка — выход.
    #[arg(long)]
    shot_landed: bool,
    /// Экран планеты, который открывается при посадке на планету с рынком (`GoodsShop`, `EquipmentShop`…); по
    /// умолчанию — сама планета `Planet`. Для снимков без рук (`--shot-landed`).
    #[arg(long)]
    landed_screen: Option<String>,
    /// С `--shot-landed`: перед снимком нажать элементы экрана планеты по именам (`GovAns0,GovAns0`), по одному, с
    /// паузой 1,5 с на ответ сервера; снимок — через 1,5 с после последнего.
    #[arg(long, value_delimiter = ',')]
    landed_clicks: Vec<String>,
    /// Навести мышь в точку окна `x,y` при входе (карточки при наведении в космосе — снимки без рук).
    #[arg(long, value_delimiter = ',')]
    mouse: Vec<f32>,
    /// С `--shot`: шаги в космосе после показа дня `--shot-day` — `key:<символ>`, `esc`,
    /// `click:<x>:<y>`, `ctrl:<x>:<y>`, `shot:<png>` (снимок посреди шагов), `until:arcade` (ждать, пока откроется
    /// бой аркады), `cheat:<слово>` (набрать чит-код с `Ctrl` и `Shift`).
    /// Для синхронизации окон `queue:1` читает следующие шаги из steps/1.txt, steps/2.txt и т.д.
    /// Файл — одна строка с переводом строки в конце, шаги через запятую, отдельная строка done завершает очередь.
    /// По одному, с паузой 1,5 с. Итог шага, команды и ответы — в журнал `--log`.
    #[arg(long, value_delimiter = ',')]
    space_steps: Vec<String>,
    /// Пауза между шагами без рук (`--space-steps`, `--landed-clicks`), мс.
    #[arg(long, default_value_t = 1500)]
    step_ms: u64,
    #[arg(skip)]
    clicked: bool,
    #[arg(skip)]
    ship_centered: bool,
    /// Выйти после показа этого дня.
    #[arg(long)]
    exit_after: Option<u32>,
    /// Сразу открыть экран корабля в космосе (как `PM_Ship`; снимки без рук).
    #[arg(long)]
    space_ship: bool,
    /// Снимки боя: в первый день с выстрелами — кадр каждые `--shot-every` тиков в эту папку
    /// (`d<день>_t<тик>.png`), после доигрывания эффектов — выход. Часы клиента — без реального времени.
    #[arg(long)]
    fight_shots: Option<PathBuf>,
    #[arg(long, default_value_t = 10)]
    shot_every: u32,
    /// Окно не забирает фокус при открытии.
    #[arg(long)]
    no_focus: bool,
    /// Без окна: кадры только в картинку (`--shot`), звука нет.
    #[arg(long)]
    headless: bool,
    /// Арена аркады без окна: файл карты в данных (`DATA/ABMap/map_01.map`), снимок — в `--shot`.
    #[arg(long)]
    arcade_preview: Option<String>,
    /// Начать с карты галактики.
    #[arg(long)]
    start_map: bool,
    /// С `--start-map`: окно звезды `InfoStar` этой звезды, как при зажатой кнопке (снимки без рук).
    #[arg(long)]
    map_star: Option<u32>,
    /// Начальный масштаб вида системы.
    #[arg(long)]
    zoom: Option<f32>,
    /// Без звука (в автоигре звук выключен всегда).
    #[arg(long)]
    mute: bool,
    /// Громкость музыки 0..1 — дополнительный множитель поверх MusicVolume.
    #[arg(long, default_value_t = 1.0)]
    music: f32,
    /// Громкость звуков 0..1 — множитель поверх `SoundVolume` настроек (у обычной игры его нет: 1).
    #[arg(long, default_value_t = 1.0)]
    sfx: f32,
    /// Размер окна (без окна — размер кадра); оба ключа — окно этого размера. Без них — по настройкам игрока
    /// («Разрешение» и «Оконный режим», [`display::initial`]); без окна и в автоигре — 1280×720.
    #[arg(long, default_value_t = 0)]
    width: u32,
    #[arg(long, default_value_t = 0)]
    height: u32,
    /// Применять режим экрана из настроек — ставит [`display::initial`].
    #[arg(skip)]
    follow_display: bool,
}

/// Размер экрана (основного монитора) в точках: текущий режим дисплея.
#[cfg(windows)]
pub(crate) fn screen_size() -> Option<(u32, u32)> {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut dm = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: структура своя, размер записан в `dmSize`; имя устройства — нет (текущий дисплей потока).
    let ok = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut dm) };
    (ok.as_bool() && dm.dmPelsWidth >= 640 && dm.dmPelsHeight >= 480)
        .then_some((dm.dmPelsWidth, dm.dmPelsHeight))
}

#[cfg(not(windows))]
pub(crate) fn screen_size() -> Option<(u32, u32)> {
    None
}

/// Время кадров: средняя частота и худший кадр — в журнал при выходе.
#[derive(Default)]
struct FrameStats {
    last: Option<Instant>,
    n: u64,
    total: f64,
    worst: f64,
    /// Прошлый кадр: картинок, строк, мс на строки, мс подготовки, мс отрисовки.
    prev: (u32, u32, f64, f64, f64),
}

impl FrameStats {
    /// Учесть начало кадра; долгие кадры — строкой в журнал игры.
    fn tick(&mut self, game: &mut game::Game) {
        let now = Instant::now();
        if let Some(prev) = self.last {
            let dt = now.duration_since(prev).as_secs_f64();
            // Первые кадры и паузы окна (свёрнуто) не в счёт.
            if dt < 1.0 && self.n < u64::MAX {
                self.n += 1;
                self.total += dt;
                if self.n > 30 {
                    self.worst = self.worst.max(dt);
                    if dt > 0.03 {
                        let (im, tx, txms, dms, rms) = self.prev;
                        game.log_line(&format!(
                            "долгий кадр {:.1} мс: подготовка {dms:.1} мс, отрисовка {rms:.1} мс; картинок {im}, строк {tx} ({txms:.1} мс)",
                            dt * 1000.0
                        ));
                    }
                }
            }
        }
        self.last = Some(now);
    }

    fn summary(&self) -> String {
        let fps = self.n as f64 / self.total.max(1e-9);
        format!(
            "кадров {}, в среднем {fps:.1} в секунду, худший кадр {:.1} мс",
            self.n,
            self.worst * 1000.0
        )
    }
}

/// Всё, что готовится до появления рендера.
type Pending = (
    mv_data::Vfs,
    text::Fonts,
    Option<std::fs::File>,
    audio::Audio,
    planets::Renderer,
    Option<assets::GfxDb>,
    Option<forms::res::Res>,
);

fn make_game(args: &Args, name: &str, net: &net::Net, p: Pending) -> game::Game {
    let (vfs, fonts, log, audio, planets_r, db, forms) = p;
    let mut g = game::Game::new(
        name.to_string(),
        vfs,
        fonts,
        net.tx.clone(),
        log,
        args.autoplay,
        audio,
        planets_r,
        db,
        forms,
    );
    g.set_game_dir(
        args.game.clone().or_else(mv_data::game_dir_from_env),
        &args.lang,
    );
    if args.headless || args.autoplay.is_some() {
        g.no_panels();
    }
    if args.start_map {
        g.show_map();
        g.map_star = args.map_star;
    }
    if let Some(s) = &args.landed_screen {
        g.landed_screen = s.clone();
    }
    if let Some(z) = args.zoom {
        g.set_zoom(z);
    }
    if let [x, y] = args.mouse[..] {
        g.mouse_move(x, y);
    }
    if args.space_ship {
        g.open_space_ship();
    }
    if args.fight_shots.is_some() {
        g.set_virtual_clock();
    }
    g
}

/// Ход снимков боя: день съёмки и последний снятый отрезок тиков.
#[derive(Default)]
struct FightShots {
    day: Option<u32>,
    slot: Option<u32>,
}

/// Снимок кадра в PNG.
pub(crate) fn save_png(gfx: &mut gfx::Gfx, draws: &[gfx::Draw], path: &std::path::Path) {
    match gfx.render_image(draws) {
        Ok(im) => match image::RgbaImage::from_raw(im.w, im.h, im.px).map(|b| b.save(path)) {
            Some(Ok(())) => println!("снимок {}", path.display()),
            other => eprintln!("снимок: {other:?}"),
        },
        Err(e) => eprintln!("снимок: {e}"),
    }
}

/// Снимки боя по тикам (`--fight-shots`); `true` — день боя доигран, пора выходить.
fn fight_frame(
    args: &Args,
    st: &mut FightShots,
    gfx: &mut gfx::Gfx,
    game: &mut game::Game,
    draws: &[gfx::Draw],
) -> bool {
    let Some(dir) = &args.fight_shots else {
        return false;
    };
    let Some((day, t, end)) = game.fight_tick() else {
        return false;
    };
    if st.day.is_none() {
        st.day = Some(day);
        game.focus_fight();
    }
    if st.day != Some(day) {
        return true;
    }
    let slot = t / args.shot_every.max(1);
    if st.slot != Some(slot) {
        st.slot = Some(slot);
        let _ = std::fs::create_dir_all(dir);
        save_png(gfx, draws, &dir.join(format!("d{day}_t{t:04}.png")));
    }
    t > end
}

/// После переноса камеры нужен кадр, чтобы маски попадания уже были на новых местах.
fn center_before_click(step: &str) -> Option<String> {
    // Предмет: щелчок сразу после переноса камеры проверял бы попадание по кадрам прежнего вида — корабль, стоявший
    // в той же точке экрана, перехватывал щелчок.
    if let Some(target) = step.strip_prefix("item:") {
        return (!target.starts_with("hover:") && !target.is_empty())
            .then(|| format!("item:hover:{target}"));
    }
    if let Some(target) = step.strip_prefix("planet:") {
        let id = target.strip_prefix("right:").unwrap_or(target);
        return id
            .parse::<u32>()
            .ok()
            .map(|id| format!("planet:hover:{id}"));
    }
    let target = step.strip_prefix("ship:")?;
    let (button, id) = target.split_once(':').unwrap_or(("", target));
    (!id.is_empty() && matches!(button, "" | "ctrl" | "right" | "double"))
        .then(|| format!("ship:hover:{id}"))
}

/// Шаги для нескольких клиентов. Каждый ждёт своего файла, пока остальные голосуют или смотрят плёнку.
/// Незаконченную строку не исполняем. Через файл доступны только обычные шаги и снимок в своей папке.
fn queued_steps(s: &str, next: u32) -> Option<Vec<String>> {
    let s = s.strip_suffix('\n')?.trim();
    let mut steps = Vec::new();
    if s != "done" {
        for step in s.split(',').map(str::trim) {
            if step.starts_with("queue:") || step.is_empty() {
                continue;
            }
            if let Some(file) = step.strip_prefix("shot:")
                && (!file.ends_with(".png") || file.contains(['/', '\\', ':']))
            {
                continue;
            }
            steps.push(step.to_owned());
        }
        steps.push(format!("queue:{next}"));
    }
    Some(steps)
}

/// После кадра: снимок, если показан нужный день и картинки догрузились (не дольше 5 с ожидания); `true` — пора
/// выходить. `since` — когда нужный день впервые оказался показан.
fn after_frame(
    args: &mut Args,
    stats: &FrameStats,
    gfx: &mut gfx::Gfx,
    game: &mut game::Game,
    draws: &[gfx::Draw],
    since: &mut Option<Instant>,
) -> bool {
    let shown = args.shot.is_some()
        && if args.shot_landed {
            game.landed_shown()
        } else {
            game.day_shown(args.shot_day)
        };
    if shown && since.is_none() {
        *since = Some(Instant::now());
    }
    static BENCH: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("MV_FRAME_BENCH").is_some());
    let waited =
        since.is_some_and(|t| t.elapsed() > Duration::from_secs(if *BENCH { 30 } else { 5 }));
    // Щелчки `--landed-clicks`: по одному, с паузой на ответ сервера; снимок — тоже после паузы.
    let paused = since.is_some_and(|t| t.elapsed() > Duration::from_millis(args.step_ms));
    if shown
        && (game.settled() || waited)
        && (!args.clicked || paused)
        && !args.landed_clicks.is_empty()
    {
        if paused || !args.clicked {
            let name = args.landed_clicks.remove(0);
            game.click_named(&name);
            args.clicked = true;
            *since = Some(Instant::now());
        }
        return false;
    }
    if args.shot.is_some()
        && let Some(n) = args
            .space_steps
            .first()
            .and_then(|s| s.strip_prefix("queue:"))
            .and_then(|s| s.parse::<u32>().ok())
    {
        let Ok(s) = std::fs::read_to_string(format!("steps/{n}.txt")) else {
            return false;
        };
        let Some(steps) = queued_steps(&s, n.saturating_add(1)) else {
            return false;
        };
        game.log_line(&format!("очередь {n}: {steps:?}"));
        args.space_steps.splice(..1, steps);
        return false;
    }
    // Снимок посреди шагов не ждёт ни покоя, ни конца плёнки: им снимают кадры идущих суток.
    if args.clicked
        && paused
        && let Some(p) = args
            .space_steps
            .first()
            .and_then(|s| s.strip_prefix("shot:"))
    {
        let p = p.to_string();
        args.space_steps.remove(0);
        save_png(gfx, draws, Path::new(&p));
        game.log_line(&format!("шаг shot: {p}"));
        *since = Some(Instant::now());
        return false;
    }
    // `until:arcade` — шаги стоят, пока не откроется бой аркады (бой начинается после суток гипера, когда — заранее
    // не знать).
    if shown
        && args
            .space_steps
            .first()
            .is_some_and(|s| s == "until:arcade")
    {
        if game.in_arcade() {
            args.space_steps.remove(0);
            game.log_line("шаг until:arcade: бой на экране");
            args.clicked = true;
            *since = Some(Instant::now());
        }
        return false;
    }
    if shown
        && !args.shot_landed
        && (game.settled() || waited)
        && (!args.clicked || paused)
        && !args.space_steps.is_empty()
    {
        if !args.ship_centered
            && let Some(hover) = center_before_click(&args.space_steps[0])
        {
            game.space_step(gfx, &hover);
            args.ship_centered = true;
            return false;
        }
        args.ship_centered = false;
        let step = args.space_steps.remove(0);
        // `shot:<png>` — снимок посреди шагов (кадры плёнки суток подряд: ворота, посадка, перелёт).
        match step.strip_prefix("shot:") {
            Some(p) => {
                save_png(gfx, draws, Path::new(p));
                game.log_line(&format!("шаг shot: {p}"));
            }
            None => game.space_step(gfx, &step),
        }
        args.clicked = true;
        *since = Some(Instant::now());
        return false;
    }
    if args.clicked && !paused {
        return false;
    }
    if let Some(path) = &args.shot
        && shown
        && (game.settled() || waited)
    {
        save_png(gfx, draws, path);
        if *BENCH && !game.settled() {
            eprintln!("Замер пропущен: сцена не загрузилась полностью");
        } else {
            gfx.bench(|g| game.draw(g));
        }
        args.shot = None;
        if args.shot_landed {
            return true;
        }
    }
    if let Some(d) = args.exit_after
        && game.day_shown(d)
        && args.shot.is_none()
    {
        let line = stats.summary();
        println!("{line}");
        game.log_line(&line);
        return true;
    }
    false
}

/// Партия на экране: игра, сеть и свой сервер (если игра запущена из главного меню).
struct Session {
    turn_copies: save_copy::TurnCopies,
    /// Ошибку, полученную до открытия окна, показывает обычный обработчик первого кадра.
    first_error: Option<String>,
    game: game::Game,
    net: net::Net,
    host: Option<mv_server::host::Host>,
    /// Гость: как войти снова тем же рейнджером, если связь с хостом оборвётся ([`Session::try_rejoin`]).
    rejoin: Option<Launch>,
    /// Связь потеряна: когда, причина, когда пробовали последний раз и сколько раз.
    lost: Option<Lost>,
    /// Это возврат после обрыва, партия ещё не пришла: отказ или новый обрыв — неудачная попытка, а не выход в меню.
    back: Option<Lost>,
    /// Партия создана на хабе: адрес хаба, пилот, этап новой игры для вступления.
    hub: Option<HubSession>,
}

/// Сессия кончилась по воле игрока — выход в меню, другая партия, закрытое окно: сервер отдаёт сохранение.
/// Своя партия на этом компьютере пишет сюда же сама; после обрыва просить некого.
impl Drop for Session {
    fn drop(&mut self) {
        if self.host.is_none() && self.lost.is_none() && self.game.welcomed() {
            self.saves_stored();
            self.game.flush_preview();
            leaving::start(
                self.net.take(),
                !self.game.guest,
                self.game.my_ship(),
                std::mem::take(&mut self.turn_copies),
                self.game.exit_preview(),
            );
        }
    }
}

/// Своя партия на хабе: номер комнаты придёт в `HubEnter` — тогда же появится, как войти снова.
struct HubSession {
    addr: String,
    pilot: String,
    stage: std::sync::Arc<std::sync::atomic::AtomicU8>,
}

/// Обрыв связи гостя и попытки переподключения.
struct Lost {
    at: Instant,
    why: String,
    tried: Option<Instant>,
    tries: u32,
    /// Проверка партии — подключение лобби «ВОЙТИ»: кто в ней, без самого входа. Начата когда.
    probe: Option<(Instant, net::Net)>,
    /// Вход при возврате отвергнут, и сам отказ не пройдёт ([`mv_proto::refusal_passes`]).
    refused: bool,
}

/// Сколько гость пробует переподключиться — не меньше, чем живёт на хабе пустая комната, — и как часто.
const REJOIN_FOR: Duration = Duration::from_secs(300);
const REJOIN_EVERY: Duration = Duration::from_secs(3);
/// Партия подключение приняла, а о себе не говорит (хозяин ещё грузит мир) — попытка не удалась.
const PROBE_FOR: Duration = Duration::from_secs(15);

/// Что сказала партия на проверку.
#[derive(Debug, PartialEq)]
enum Probed {
    /// Свой рейнджер на месте и свободен — входить.
    Mine,
    /// Рейнджера с этим именем в партии нет: хозяин загрузил раннее сохранение или начал другую игру. Вход завёл бы нового
    /// рейнджера с выбором по умолчанию.
    Stranger,
    /// Нужен пароль, которого клиент не знает.
    Password(String),
    /// Нет связи или прежняя связь ещё не закрыта — пробовать дальше.
    Fail(String),
    /// Отказ, который сам не пройдёт: другая сборка, комнаты больше нет.
    Refused(String),
}

/// Ответ партии на проверку для рейнджера `name`; `None` — главного ещё не сказано.
fn probed(name: &str, net: &net::Net) -> Option<Probed> {
    use mv_proto::ServerMsg as M;
    while let Ok(e) = net.rx.try_recv() {
        return Some(match e {
            net::NetEvent::Lost(e) => Probed::Fail(e),
            net::NetEvent::Msg(m, _) => match *m {
                M::Error(e) if mv_proto::refusal_passes(&e) => Probed::Fail(e),
                M::Error(e) => Probed::Refused(e),
                M::PasswordNeeded { wrong } => Probed::Password(net::password_text(wrong)),
                M::Waiting {
                    players,
                    free,
                    delta: false,
                    ..
                } => {
                    if !screens::party_lobby::known_ranger(name, &players, &free) {
                        Probed::Stranger
                    } else if players.iter().any(|p| p.online && p.name == name.trim()) {
                        Probed::Fail("прежняя связь этого рейнджера ещё не закрыта".into())
                    } else {
                        Probed::Mine
                    }
                }
                _ => continue,
            },
        });
    }
    None
}

/// Шаг переподключения.
#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    /// Новая надпись окна обрыва.
    Say(String),
    Enter,
    /// Возвращаться некем: лобби «ВОЙТИ» с причиной.
    Leave(String),
    /// Партия не пустит и дальше: главное меню с причиной, как при отказе обычному входу.
    Refused(String),
}

impl Lost {
    fn new(why: String) -> Self {
        Self {
            at: Instant::now(),
            why,
            tried: None,
            tries: 0,
            probe: None,
            refused: false,
        }
    }

    /// Сообщение сервера до входа в партию при возврате: запомнить отказ, который повтор не исправит.
    fn heard(&mut self, m: &mv_proto::ServerMsg) {
        match m {
            mv_proto::ServerMsg::Error(e) => self.refused |= !mv_proto::refusal_passes(e),
            // Пароль сам не найдётся.
            mv_proto::ServerMsg::PasswordNeeded { .. } => self.refused = true,
            _ => {}
        }
    }

    fn text(&self) -> String {
        match self.tries {
            0 => format!("{} — переподключение…", self.why),
            n => format!("{} — переподключение… (попытка {n})", self.why),
        }
    }

    /// Раз в [`REJOIN_EVERY`] спросить партию `addr` о рейнджере `name`; срок [`REJOIN_FOR`] вышел — больше не пробовать.
    fn step(&mut self, addr: &str, name: &str) -> Step {
        if self.at.elapsed() > REJOIN_FOR {
            self.probe = None;
            if std::mem::replace(&mut self.tries, u32::MAX) == u32::MAX {
                return Step::Wait;
            }
            eprintln!(
                "сеть: переподключение не удалось за {} с",
                REJOIN_FOR.as_secs()
            );
            return Step::Say(format!("{} — переподключиться не удалось", self.why));
        }
        let Some((since, net)) = &self.probe else {
            if self.tried.is_none_or(|t| t.elapsed() >= REJOIN_EVERY) {
                self.tried = Some(Instant::now());
                self.tries += 1;
                let net = net::start_probe(addr.to_string(), name.to_string());
                self.probe = Some((Instant::now(), net));
            }
            return Step::Wait;
        };
        let late = since.elapsed() > PROBE_FOR;
        let Some(got) =
            probed(name, net).or_else(|| late.then(|| Probed::Fail("хост не отвечает".into())))
        else {
            return Step::Wait;
        };
        self.probe = None;
        eprintln!(
            "сеть: переподключение к {addr}, попытка {}: {got:?}",
            self.tries
        );
        match got {
            Probed::Mine => Step::Enter,
            Probed::Stranger => Step::Leave(format!(
                "Рейнджера «{name}» в этой партии больше нет: хозяин загрузил раннее сохранение или начал другую игру.\n\n\
                 Войдите заново — можно создать нового рейнджера."
            )),
            Probed::Password(text) => Step::Leave(text),
            Probed::Refused(text) => Step::Refused(text),
            Probed::Fail(e) => {
                self.why = e;
                Step::Say(self.text())
            }
        }
    }
}

impl Session {
    /// Сообщения сервера — в игру. Свой сервер не загрузил мир — текст ошибки (для главного меню).
    fn poll(&mut self) -> Option<String> {
        if self.first_error.is_some() {
            return self.first_error.take();
        }
        if let Some(h) = &self.host {
            match h.status.try_recv() {
                Ok(Ok((line, screen))) => {
                    self.game.log_line(&format!("свой сервер: {line}"));
                    self.game.restore_from_save(screen);
                }
                Ok(Err(e)) => return Some(format!("Сохранение не загрузилось: {e}")),
                // Свой сервер сообщает экран до запуска сети и сразу закрывает канал.
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        // Хозяин сменил пароль партии в настройках.
        if (self.host.is_some() || self.hub.is_some() || self.game.owns_party())
            && self.game.welcomed()
            && let Some(p) = screens::settings::take_party_lock()
        {
            if let Some(LaunchKind::Join { addr, .. }) = self.rejoin.as_ref().map(|l| &l.what) {
                net::remember_password(addr, &p);
            }
            let _ = self.net.tx.send(mv_proto::ClientMsg::PartyLock(p));
        }
        while let Ok(e) = self.net.rx.try_recv() {
            match e {
                net::NetEvent::Msg(m, timing) => match *m {
                    // Хаб: этап новой игры — вступлению, вход в комнату — как войти снова, сохранение —
                    // в свою папку `Save`.
                    mv_proto::ServerMsg::HubStage(k) => {
                        if let Some(h) = &self.hub {
                            h.stage.store(k, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                    mv_proto::ServerMsg::HubEnter {
                        room, line, screen, ..
                    } => {
                        if let Some(h) = &self.hub {
                            hub_saves::enter(&format!("{}#{room}", h.addr));
                            if !line.is_empty() {
                                self.game.log_line(&format!(
                                    "сервер {}, комната {room}: {line}",
                                    h.addr
                                ));
                            }
                            self.game.restore_from_save(screen);
                            self.rejoin = Some(Launch {
                                what: LaunchKind::Join {
                                    addr: format!("{}#{room}", h.addr),
                                    ranger: mv_proto::NewRanger::default(),
                                },
                                pilot: h.pilot.clone(),
                            });
                        }
                    }
                    // Распаковка и запись — в своём потоке, итог — [`Session::saves_stored`].
                    mv_proto::ServerMsg::SaveFile { name, gz } => {
                        self.turn_copies.submit(name, gz, self.game.my_ship());
                    }
                    m => {
                        if let Some(b) = &mut self.back {
                            b.heard(&m);
                        }
                        self.game.recv(m, timing)
                    }
                },
                net::NetEvent::Lost(s) => {
                    // Причина обрыва — в журнал.
                    eprintln!("сеть: {s}");
                    // Гость, уже бывший в партии, переподключается сам: обрыв сети на несколько секунд или загрузка
                    // сейва у хоста (его сервер перезапускается) не выбрасывают его в меню. Обрыв при самом возврате и
                    // занятое прежней связью имя — неудачная попытка, срок общий; отказ,
                    // который сам не пройдёт (другие моды, нет мест), — в меню с причиной.
                    let was = self.back.take();
                    let was = was.filter(|b| !self.game.welcomed() && !b.refused);
                    let ours = self.game.welcomed() || was.is_some();
                    if self.rejoin.is_some() && ours && self.lost.is_none() {
                        let lost = match was {
                            Some(l) => Lost { why: s, ..l },
                            None => Lost::new(s),
                        };
                        self.game.lost = Some(lost.text());
                        self.lost = Some(lost);
                    } else if self.lost.is_none() {
                        // До входа в мир (отказ хаба или сервера, нет связи) — в главное меню, причина — окном игры; в партии — окно поверх игры.
                        if !self.game.welcomed() {
                            return Some(s);
                        }
                        self.game.lost = Some(s);
                    }
                }
            }
        }
        self.saves_stored();
        self.game.release_held();
        None
    }

    /// Сохранения партии хаба, записанные с прошлого кадра, — игре: картинки строк и сообщения.
    fn saves_stored(&mut self) {
        for s in self.turn_copies.stored() {
            self.game.save_stored(s);
        }
    }

    /// Гость без связи: спрашивать партию, пока она не ответит, что его рейнджер на месте, — и войти заново (новая сессия
    /// тем же рейнджером, как «Войти» из меню). Через [`REJOIN_FOR`] — бросить, надпись остаётся.
    fn try_rejoin(&mut self) -> Option<Next> {
        let l = self.lost.as_mut()?;
        let rejoin = self.rejoin.as_ref()?;
        let LaunchKind::Join { addr, .. } = &rejoin.what else {
            return None;
        };
        match l.step(addr, &rejoin.pilot) {
            Step::Wait => None,
            Step::Say(text) => {
                self.game.lost = Some(text);
                None
            }
            Step::Enter => {
                // Обрыв остаётся и здесь: брошенная сессия ничего у сервера не просит ([`Drop`]).
                let l = Lost {
                    tried: l.tried,
                    tries: l.tries,
                    at: l.at,
                    ..Lost::new(l.why.clone())
                };
                Some(Next::Back(Box::new((rejoin.clone(), l))))
            }
            Step::Leave(text) => Some(Next::Lobby(text)),
            Step::Refused(text) => Some(Next::Menu(Some(text))),
        }
    }
}

/// Куда ложится сохранение сервера с постоянным именем `name`.
fn hub_save_path(name: &str) -> Option<std::path::PathBuf> {
    let dir = screens::save_load::save_dir()?;
    Some(dir.join(format!(
        "{}.{}",
        hub_saves::clean(name)?,
        mv_server::savegame::EXT
    )))
}

/// Загрузка файла `path` на хаб: запрос и сам файл, сжатый gzip. Своё сохранение партии у сервера, скорее всего, есть —
/// файл уйдёт, только если он попросит; сейву обычной игры там взяться неоткуда.
fn hub_load(path: &Path, party: mv_proto::HubParty) -> anyhow::Result<(mv_proto::HubNew, Vec<u8>)> {
    use sha2::{Digest, Sha256};
    let raw = std::fs::read(path).with_context(|| format!("{}", path.display()))?;
    let gz = mv_server::hub::gzip(&raw);
    let file = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| "save.sav".into());
    println!(
        "сохранение для сервера: {file}, {} КБ (сжато {} КБ)",
        raw.len() / 1024,
        gz.len() / 1024
    );
    let size = gz.len() as u64;
    let ours = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(mv_server::savegame::EXT));
    let room = if ours {
        mv_proto::HubNew::LoadKnown {
            file,
            size,
            party,
            known: Box::new(mv_proto::SaveId {
                size: raw.len() as u64,
                sha256: Sha256::digest(&raw).into(),
            }),
        }
    } else {
        mv_proto::HubNew::Load { file, size, party }
    };
    Ok((room, gz))
}

/// «Создать» и «Загрузить» через хаб: партия — комната сервера из настройки «Сервер мультиплеера».
/// Новая игра — по выбору экрана новой игры, загрузка — файл сохранения уходит на сервер. Таймер хода, чат и сохранение
/// по суткам — настройки «Мультиплеер» на момент создания.
fn start_hub_session(
    args: &Args,
    dir: &Path,
    l: &Launch,
    server: String,
    menu_audio: Option<audio::Audio>,
) -> anyhow::Result<Session> {
    let name = match l.pilot.trim() {
        "" => "Рейнджер".to_string(),
        p => p.to_string(),
    };
    let live = screens::settings::live();
    let (death_penalty, death_capsule) = live.death();
    let party = mv_proto::HubParty {
        private_treasury: live.private_treasury,
        private_storage: live.private_storage,
        private_maps: live.private_maps,
        private_survey: live.private_survey,
        private_probes: live.private_probes,
        private_clan_side: live.private_clan_side,
        private_clan_story: live.private_clan_story,
        death_penalty,
        capsule_days: live.capsule_days,
        death_capsule,
        timer_ms: screens::settings::turn_timer_ms(),
        chat: live.chat,
        turn_save: live.turn_save,
        continuous: screens::settings::continuous(),
        // Бои партии и предел игроков — настройки «Мультиплеер» создателя.
        battle_pvp: screens::settings::battle_pvp(),
        max_players: live.max_players,
    };
    let (room, upload) = match &l.what {
        LaunchKind::New {
            seed,
            race,
            character,
            background,
            levels,
            face,
            skills,
            items,
            iron,
            rules,
        } => (
            mv_proto::HubNew::New {
                game: Box::new(mv_proto::HubNewGame {
                    seed: *seed,
                    race: *race,
                    character: *character,
                    background: *background,
                    difficulty: *levels,
                    rules: rules.clone(),
                    face: *face,
                    skills: *skills,
                    items: *items,
                    iron: *iron,
                }),
                party,
            },
            None,
        ),
        LaunchKind::Sav(path) => {
            let (room, gz) = hub_load(path, party)?;
            (room, Some(gz))
        }
        _ => anyhow::bail!("через сервер — только новая игра и загрузка"),
    };
    println!(
        "партия на сервере {server}: {}, игрок «{name}»",
        l.describe()
    );
    let hello: net::Hello = {
        let name = name.clone();
        Box::new(move |_| mv_proto::ClientMsg::Hello {
            protocol: mv_proto::PROTOCOL,
            name,
            mods: mv_data::install::network_choice(),
        })
    };
    let net = net::start_route(
        server.clone(),
        net::Route::Create {
            name: name.clone(),
            room,
            upload,
            password: screens::settings::party_password(),
        },
        hello,
    );
    let pending = load_pending(args, dir, &name, menu_audio)?;
    let mut game = make_game(args, &name, &net, pending);
    game.server_addr = server.clone();
    let stage = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
    if matches!(l.what, LaunchKind::New { .. }) && !args.headless && args.autoplay.is_none() {
        game.intro_start(&name);
        game.intro_stage = Some(stage.clone());
    }
    if matches!(l.what, LaunchKind::Sav(_)) && !args.headless && args.autoplay.is_none() {
        game.upload = Some(net.file.clone());
        game.load_start();
    }
    Ok(Session {
        game,
        net,
        host: None,
        rejoin: None,
        turn_copies: Default::default(),
        first_error: None,
        lost: None,
        hub: Some(HubSession {
            addr: server,
            pilot: name,
            stage,
        }),
        back: None,
    })
}

/// Всё для игры, кроме окна: пакеты, шрифты, журнал, звук, планеты, конфигурация игры, формы.
fn load_pending(
    args: &Args,
    dir: &Path,
    name: &str,
    menu_audio: Option<audio::Audio>,
) -> anyhow::Result<Pending> {
    let vfs = assets::open_packages(dir, &args.lang)?;
    let fonts = text::Fonts::load();
    let log = match &args.log {
        Some(p) => Some(std::fs::File::create(p).with_context(|| format!("{}", p.display()))?),
        None => None,
    };
    let audio = if args.mute || args.headless || args.autoplay.is_some() {
        audio::Audio::off()
    } else if let Some(player) = menu_audio {
        player
    } else {
        let seed = name
            .bytes()
            .fold(7u32, |h, b| h.wrapping_mul(31) ^ u32::from(b));
        audio::Audio::start(
            vfs.clone(),
            args.music.clamp(0.0, 1.0),
            args.sfx.clamp(0.0, 1.0),
            seed,
        )
    };
    let db = assets::GfxDb::load(dir, &args.lang);
    if db.is_none() {
        eprintln!("конфигурация игры CFG\\*.dat не прочитана — графика по угаданным таблицам");
    }
    let forms = db
        .as_ref()
        .map(|db| forms::res::Res::new(db.cfg.clone(), vfs.clone(), vfs.clone()));
    Ok((
        vfs.clone(),
        fonts,
        log,
        audio,
        planets::Renderer::start(vfs),
        db,
        forms,
    ))
}

/// Порт партии свободен: ждать до 5 с, пока его отпустит прошлая партия. Держит его
/// чужая программа — ждать нечего: окно стояло бы зря.
fn bind_wait(port: u16) -> std::io::Result<()> {
    let t0 = std::time::Instant::now();
    loop {
        match std::net::TcpListener::bind(("0.0.0.0", port)) {
            Ok(_) => return Ok(()),
            Err(e)
                if !mv_server::host::closing()
                    || t0.elapsed() >= std::time::Duration::from_secs(5) =>
            {
                return Err(e);
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
}

/// Суток предпрогона новой игры: первый день игры — 301.
const PRERUN_DAYS: u32 = 301;

/// Порт партии из главного меню: «Новая игра» и «Загрузить» слушают сеть на нём, «Войти» стучится на него по умолчанию.
const MENU_PORT: u16 = 27215;

fn menu_port(local_only: bool, check: impl FnOnce(u16) -> std::io::Result<()>) -> u16 {
    if local_only {
        return 0;
    }
    match check(MENU_PORT) {
        Ok(()) => MENU_PORT,
        Err(e) => {
            println!("порт {MENU_PORT} занят ({e}) — партия без сети");
            0
        }
    }
}

/// Строка хозяину: партия поднялась без сети.
fn port_taken() -> String {
    format!(
        "Порт {MENU_PORT} занят другой программой (или вторым окном игры): в эту партию никто не сможет войти. Закройте \
         её и загрузите партию снова."
    )
}

/// Вход в чужую партию `addr` игроком `pilot`; `back` — возврат после обрыва: связь только что проверена, а новый обрыв —
/// повод пробовать дальше ([`Session::try_rejoin`]).
fn join_session(
    args: &Args,
    dir: &Path,
    (addr, pilot, ranger): (&str, &str, mv_proto::NewRanger),
    back: Option<Lost>,
    menu_audio: Option<audio::Audio>,
) -> anyhow::Result<Session> {
    let name = match pilot.trim() {
        "" => "Рейнджер".to_string(),
        p => p.to_string(),
    };
    let (plain, room) = net::split_hub(addr);
    println!("вход в партию {addr}: игрок «{name}»");
    if room.is_some() {
        hub_saves::enter(addr);
    }
    let net = net::start_join(addr.to_string(), name.clone(), Some(ranger));
    // Таймер хода — хоста: вкладка «Мультиплеер» показывает его без выбора.
    screens::settings::party_join();
    let pending = load_pending(args, dir, &name, menu_audio)?;
    let mut game = make_game(args, &name, &net, pending);
    game.server_addr = plain;
    // Партия хаба присылает сохранения каждому: «гость» — только у чужого своего сервера.
    game.guest = room.is_none();
    // Первый вход: до ответа хозяина — заставка загрузки, как у своей партии.
    if back.is_none() && !args.headless && args.autoplay.is_none() {
        game.load_start();
    }
    Ok(Session {
        game,
        net,
        host: None,
        hub: None,
        // Снова — уже своим рейнджером (выбор экрана создания не нужен).
        rejoin: Some(Launch {
            what: LaunchKind::Join {
                addr: addr.to_string(),
                ranger: mv_proto::NewRanger::default(),
            },
            pilot: name,
        }),
        turn_copies: Default::default(),
        first_error: None,
        lost: None,
        back,
    })
}

/// «Загрузить» или «Новая игра» в главном меню: свой сервер на сейве обычной игры или на новой галактике генератора,
/// подключение к нему, игра. Сервер слушает сеть (`0.0.0.0`, порт [`MENU_PORT`]) — партия сразу сетевая, в неё входят
/// «Войти»; порт занят — партия только своя (`127.0.0.1`, свободный порт). Имя игрока — пилот
/// сейва (первый вошедший получает рейнджера сейва) или имя с экрана новой игры (новый рейнджер в звезде игрока).
/// «Войти» — без своего сервера: подключение к хосту, новое имя — рейнджер с выбором экрана создания.
fn start_session(
    args: &Args,
    dir: &Path,
    l: &Launch,
    menu_audio: Option<audio::Audio>,
) -> anyhow::Result<Session> {
    if let LaunchKind::Join { addr, ranger } = &l.what {
        // Хост проверяет сама связь, в своём потоке: окно не стоит, а молчит хост — через несколько секунд главное меню с
        // причиной.
        return join_session(args, dir, (addr, &l.pilot, *ranger), None, menu_audio);
    }
    // Сервер мультиплеера в настройках — партия на нём; пусто — свой сервер, как раньше.
    // Проверка памяти всегда поднимает локальный сервер. Даже при заполненном
    // адресе хаба её сейвы и многократные входы должны остаться на этой машине.
    if args.cycle_sav.is_none()
        && let Some(server) = screens::settings::server()
        && matches!(l.what, LaunchKind::New { .. } | LaunchKind::Sav(_))
    {
        return start_hub_session(args, dir, l, server, menu_audio);
    }
    let (game, lang) = (dir.to_path_buf(), args.lang.clone());
    let local_only =
        args.cycle_sav.is_some() || std::env::var("MV_SIDE_LOCAL").as_deref() == Ok("1");
    let port = menu_port(local_only, bind_wait);
    let hnet = Some(mv_server::host::HostNet {
        port,
        private_treasury: screens::settings::live().private_treasury,
        private_storage: screens::settings::live().private_storage,
        private_maps: screens::settings::live().private_maps,
        private_survey: screens::settings::live().private_survey,
        private_probes: screens::settings::live().private_probes,
        private_clan_side: screens::settings::live().private_clan_side,
        private_clan_story: screens::settings::live().private_clan_story,
        // Штраф за гибель — настройка «Мультиплеер» хоста, при создании и загрузке.
        capsule_days: screens::settings::live().capsule_days,
        death: screens::settings::live().death(),
        // Таймер хода — настройка «Мультиплеер» хоста; меняется и посреди
        // партии (`Host::timer`).
        timer_ms: screens::settings::turn_timer_ms(),
        // Чат партии — тоже настройка «Мультиплеер», меняется посреди партии (`Host::chat`).
        chat: screens::settings::live().chat,
        continuous: screens::settings::continuous(),
        // Бои партии — меняются и посреди партии (`Host::battle`); предел игроков.
        battle_pvp: screens::settings::battle_pvp(),
        max_players: screens::settings::live().max_players,
        // Пароль партии — меняется и посреди партии (`Session::poll`).
        password: screens::settings::party_password(),
    });
    // Сохранения партии своего сервера — в папке `Save` пользователя (протокол 32).
    let saves = screens::save_load::save_dir();
    // Сохранение по суткам `TurnSave` своего сервера — по настройке `TurnSaveStep`.
    let turn_save = screens::settings::live().turn_save;
    let host = match &l.what {
        // Своё сохранение партии или сейв обычной игре — по расширению.
        LaunchKind::Sav(sav)
            if sav
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case(mv_server::savegame::EXT)) =>
        {
            mv_server::host::Host::start_saved(sav.clone(), game, lang, saves, turn_save, hnet)?
        }
        LaunchKind::Sav(sav) => {
            mv_server::host::Host::start_sav(sav.clone(), game, lang, saves, turn_save, hnet)?
        }
        LaunchKind::New {
            seed,
            race,
            character,
            background,
            levels,
            face,
            skills,
            items,
            iron,
            rules,
        } => mv_server::host::Host::start_new(
            mv_server::host::NewParams {
                seed: *seed,
                race: *race,
                character: *character,
                background: *background,
                difficulty: *levels,
                rules: rules.clone(),
                prerun: PRERUN_DAYS,
                name: match l.pilot.trim() {
                    "" => "Рейнджер".to_string(),
                    p => p.to_string(),
                },
                face: *face,
                skills: *skills,
                items: *items,
                iron: *iron,
            },
            game,
            lang,
            saves,
            turn_save,
            hnet,
        )?,
        LaunchKind::Arcade(_) => anyhow::bail!("аркадный бой — не партия"),
        LaunchKind::Join { .. } => unreachable!("вход — выше"),
    };
    if host.shared_saves {
        let notice = "Другая партия уже использует эту папку сохранений. Автосохранения двух партий могут заменять друг друга. Сохраняйтесь вручную под разными именами.";
        eprintln!("{notice}");
        #[cfg(windows)]
        warning_box(notice);
    }
    let name = match l.pilot.trim() {
        "" => "Рейнджер".to_string(),
        p => p.to_string(),
    };
    println!(
        "свой сервер: порт {}, {}, игрок «{name}»",
        host.port,
        l.describe()
    );
    // Таймер хода своего сервера — по вкладке «Мультиплеер»: «Применить» посреди партии меняет его сразу.
    screens::settings::party_host(
        host.timer.clone(),
        host.chat.clone(),
        host.flow.clone(),
        host.battle.clone(),
    );
    let own = format!("127.0.0.1:{}", host.port);
    net::remember_password(&own, &screens::settings::party_password());
    let net = net::start(own, name.clone());
    let pending = load_pending(args, dir, &name, menu_audio)?;
    let mut game = make_game(args, &name, &net, pending);
    game.server_addr = format!("127.0.0.1:{}", host.port);
    game.own_server = true;
    if port == 0 && !local_only {
        game.entry_note = Some(port_taken());
    }
    // Новая игра — вступление, пока партия создаётся. `SkipIntro` (`--skip-intro`) у обычной игры
    // убирает только заставки запуска, вступление идёт всегда; без него — только без окна и в автоигре.
    if matches!(l.what, LaunchKind::New { .. }) && !args.headless && args.autoplay.is_none() {
        game.intro_start(&name);
        game.intro_stage = Some(host.stage.clone());
    }
    // Загрузка сейва — панель `ML.GameLoad`; без окна и в автоигре — без неё.
    if matches!(l.what, LaunchKind::Sav(_)) && !args.headless && args.autoplay.is_none() {
        game.load_start();
    }
    Ok(Session {
        game,
        net,
        host: Some(host),
        rejoin: None,
        turn_copies: Default::default(),
        first_error: None,
        lost: None,
        back: None,
        hub: None,
    })
}

/// Размер окна экранов из `ML` (не меньше 1024×600).
fn form_size(args: &Args) -> (u32, u32) {
    (args.width.max(1024), args.height.max(600))
}

/// Экран из дерева `ML` без сервера; `MainForm` — главное меню с музыкой; `intro` — сначала заставки.
fn open_menu(
    args: &Args,
    dir: &Path,
    screen: &str,
    intro: bool,
) -> anyhow::Result<form_view::FormView> {
    let size = form_size(args);
    let vfs = assets::open_packages(dir, &args.lang)?;
    let audio = if args.mute || args.headless {
        audio::Audio::off()
    } else {
        // Музыка — только у главного меню; прочие экраны показываются без неё.
        let music = if screen == "MainForm" {
            args.music
        } else {
            0.0
        };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.subsec_nanos());
        audio::Audio::start(vfs.clone(), music, args.sfx, seed)
    };
    let mut view = form_view::FormView::open(
        vfs,
        dir,
        &args.lang,
        screen,
        (size.0 as i32, size.1 as i32),
        audio,
        args.demo,
    )?;
    // Заставки — если не `--skip-intro` и в настройках не стоит `SkipIntro`.
    if intro && !args.skip_intro && screens::settings::live().intro {
        view.start_intro();
    }
    Ok(view)
}

/// [`open_menu`], а не открылось с модами — без них и с окном о причине: иначе клиент с испорченным модом закрывался бы
/// молча при каждом запуске, и выключить мод было бы негде. Записанный выбор прежний.
fn open_menu_or_plain(
    args: &Args,
    dir: &Path,
    screen: &str,
    intro: bool,
) -> anyhow::Result<form_view::FormView> {
    let e = match open_menu(args, dir, screen, intro) {
        Ok(v) => return Ok(v),
        Err(e) if mv_data::install::chosen_mods(dir).is_empty() => return Err(e),
        Err(e) => e,
    };
    eprintln!("меню с модами не открылось: {e:#}");
    mv_data::install::set_mods(Some(Vec::new()));
    let mut v = open_menu(args, dir, screen, false)?;
    v.notice_error(&format!(
        "С включёнными модами игра не открылась, сейчас они выключены.\n\n{e:#}\n\nУберите неисправный мод в окне \
         «Модификации»."
    ));
    Ok(v)
}

/// Без окна: тот же кадр каждые ~16 мс, но только в память; снимок и выход — как в окне. `true` — «Выход» из меню
/// игры (в главное меню).
fn run_game_headless(args: &mut Args, s: &mut Session) -> anyhow::Result<bool> {
    let mut gfx = gfx::Gfx::headless(args.width, args.height)?;
    let mut stats = FrameStats::default();
    let mut since = None;
    let mut fight = FightShots::default();
    let tick = Duration::from_millis(16);
    loop {
        let t0 = Instant::now();
        if let Some(e) = s.poll() {
            anyhow::bail!("{e}");
        }
        if let Some(l) = s.game.lost.take() {
            s.game.log_line(&l);
            anyhow::bail!("{l}");
        }
        stats.tick(&mut s.game);
        let t1 = Instant::now();
        let draws = s.game.draw(&mut gfx);
        let t2 = Instant::now();
        gfx.render(&draws);
        s.game.frame_presented();
        let (im, tx, txms) = s.game.take_frame_work();
        stats.prev = (
            im,
            tx,
            txms,
            t2.duration_since(t1).as_secs_f64() * 1000.0,
            t2.elapsed().as_secs_f64() * 1000.0,
        );
        if after_frame(args, &stats, &mut gfx, &mut s.game, &draws, &mut since)
            || fight_frame(args, &mut fight, &mut gfx, &mut s.game, &draws)
        {
            return Ok(false);
        }
        if s.game.exit_to_menu {
            return Ok(true);
        }
        if let Some(rest) = tick.checked_sub(t0.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

/// Без окна: экран по шагам `--form-steps`. В главном меню «Загрузить» — партия на своём сервере (шаги
/// `--space-steps`, снимок `--shot`); «Выход» из меню игры — снова главное меню, его состояние — на консоль.
fn run_form_headless(args: &mut Args, dir: &Path, screen: &str, intro: bool) -> anyhow::Result<()> {
    let size = form_size(args);
    let mut view = open_menu(args, dir, screen, intro)?;
    let mut gfx = gfx::Gfx::headless(size.0, size.1)?;
    let launch =
        form_view::run_headless(&mut view, &mut gfx, args.shot.as_deref(), &args.form_steps)?;
    let Some(l) = launch else {
        return Ok(());
    };
    drop(view);
    // Аркадный бой из меню: до конца наезда камеры, снимок `--shot`.
    if let LaunchKind::Arcade(map) = &l.what {
        let mut v = arcade_view::ArcadeView::open(
            dir,
            &args.lang,
            map,
            (size.0 as i32, size.1 as i32),
            true,
            audio::Audio::off(),
        )?;
        return arcade_view::run_headless(&mut v, &mut gfx, args.shot.as_deref());
    }
    let mut s = start_session(args, dir, &l, None)?;
    if !run_game_headless(args, &mut s)? {
        return Ok(());
    }
    // «Загрузить» из меню игры: новая партия на выбранном сохранении.
    while let Some(l) = s.game.load_after.take() {
        drop(s);
        s = start_session(args, dir, &l, None)?;
        if !run_game_headless(args, &mut s)? {
            return Ok(());
        }
    }
    drop(s);
    let mut view = open_menu(args, dir, "MainForm", false)?;
    form_view::run_headless(&mut view, &mut gfx, None, &[])?;
    println!("главное меню после выхода из игры: {}", view.state());
    Ok(())
}

/// Что на экране окна: главное меню (и экраны без сервера) или игра. Окно одно на весь запуск: цикл событий у
/// программы один.
enum Mode {
    Menu(Box<form_view::FormView>),
    Game(Box<Session>),
    Arcade(Box<arcade_view::ArcadeView>),
}

/// Переход окна после события: «Загрузить» в меню — игра на своём сервере; «Выход» из меню игры или ошибка загрузки —
/// главное меню (с сообщением).
enum Next {
    Launch(Launch),
    /// Возврат в партию после обрыва связи: как войти и с какого времени пробуем.
    Back(Box<(Launch, Lost)>),
    Menu(Option<String>),
    /// Главное меню с лобби «ВОЙТИ» и сообщением: вернуться своим рейнджером не вышло.
    Lobby(String),
    /// Главное меню с экраном выбора арен.
    Arcades,
    /// Бой арены начался в лобби: связь и описание.
    Arena(Box<(arena_link::ArenaLink, Box<mv_proto::ArenaStart>)>),
    /// Из боя арены — в его лобби.
    ArenaLobby(Box<arena_link::ArenaLink>),
    /// Бой арены оборвался (связь потеряна, создатель вышел): экран арен с сообщением.
    ArenaGone(String),
    /// Главное меню с «Рекордами» после конца игры; `true` — сперва «Об авторах».
    Score(bool),
    /// Перезапуск сессии после настроек: звук заново по настройкам, экран загрузки, меню.
    Restart,
}

impl Next {
    /// Вход в партию — сам после обрыва связи или «Войти» игрока: окно идущего планетарного боя переходит в неё.
    fn returns(&self) -> bool {
        match self {
            Next::Back(_) => true,
            Next::Launch(l) => matches!(l.what, LaunchKind::Join { .. }),
            _ => false,
        }
    }
}

struct App {
    wake: Option<Instant>,
    display: Option<display::Display>,
    args: Args,
    dir: PathBuf,
    stats: FrameStats,
    shot_since: Option<Instant>,
    gfx: Option<gfx::Gfx>,
    mode: Option<Mode>,
    // В локальной аркаде оставляем уже открытый список арен и его текстуры.
    arcade_menu: Option<(u32, Box<form_view::FormView>)>,
    title: String,
    mods: winit::keyboard::ModifiersState,
    /// Кадры меню, худший кадр и время прошлого — на консоль при выходе (`--quit-ms`).
    frames: u32,
    worst_ms: f64,
    last: Option<Instant>,
    /// Курсор игры: системным курсором с картинкой игры, на шагах без рук — в кадре.
    cursor: cursor::GameCursor,
    cursor_at: Option<(i32, i32)>,
    /// Запуск с шагами `--form-steps`: системную мышь не двигаем и после последнего шага.
    hands_off: bool,
    /// Пауза шага `wait:мс` из `--form-steps` в окне меню.
    step_wait: Option<Instant>,
    /// Отчёт об ошибке поверх боя аркады, начатого из главного меню; у меню и партии — свои.
    arcade_bug: screens::bug_report::Layer,
    arcade_announce: screens::announce::Layer,
    /// Шаг `burst:<префикс>:<n>`: снимки n показанных кадров подряд (`<префикс>_NN.png`) — мелькания при смене экрана.
    burst: Option<(String, u32, u32)>,
    /// Когда открыт нынешний режим окна и сколько партий уже загружено (`--cycle-sav`).
    mode_since: Instant,
    cycles_done: u32,
    cycle_stage: u8,
}

/// Курсор — в точку (ширина − 2, высота − 2) окна: наезд камеры аркады кончился. Только у окна в фокусе:
/// чужую мышь не двигаем.
fn cursor_corner(gfx: &gfx::Gfx) {
    let Some(w) = gfx.window.as_ref().filter(|w| w.has_focus()) else {
        return;
    };
    let (width, height) = gfx.size();
    let (x, y) = gfx.frame_to_window(f64::from(width - 2.), f64::from(height - 2.));
    let at = winit::dpi::PhysicalPosition::new(x, y);
    if let Err(e) = w.set_cursor_position(at) {
        eprintln!("курсор: {e}");
    }
}

/// Шаг без рук `--form-steps` в окне аркадного боя: `key:<код>` — нажать и
/// отпустить, `down:` / `up:` — нажать или отпустить, `wait:<мс>`, `shot:<png>`, `until:end` — ждать панели итога.
fn arcade_step(
    steps: &mut Vec<String>,
    wait: &mut Option<Instant>,
    v: &mut arcade_view::ArcadeView,
    gfx: &mut gfx::Gfx,
    draws: &[gfx::Draw],
) {
    let now = Instant::now();
    if steps.is_empty() || wait.is_some_and(|w| now < w) {
        return;
    }
    let s = steps.remove(0);
    *wait = None;
    let p: Vec<&str> = s.split(':').collect();
    let arg = p.get(1).copied().unwrap_or("");
    match p[0] {
        "shot" => save_png(gfx, draws, Path::new(s.strip_prefix("shot:").unwrap_or(""))),
        "wait" => *wait = Some(now + Duration::from_millis(arg.parse().unwrap_or(0))),
        "key" => {
            v.key(arg, "", false, false);
            v.key_up(arg);
        }
        "down" => v.key(arg, "", false, false),
        "up" => v.key_up(arg),
        "until" => {
            let ok = match arg {
                "end" => v.outcome().is_some(),
                _ => v.settled(),
            };
            if !ok {
                steps.insert(0, s);
                *wait = Some(now + Duration::from_millis(100));
                return;
            }
        }
        _ => eprintln!("шаг не понят: {s}"),
    }
    println!(
        "шаг {s}: итог {:?}{}",
        v.outcome(),
        v.arena_report().map_or(String::new(), |r| format!(", {r}"))
    );
}

/// Места частей отчёта об ошибке поверх боя аркады.
fn arcade_bug_geom(bug: &screens::bug_report::Layer, gfx: &gfx::Gfx) -> screens::bug_report::Geom {
    let (w, h) = gfx.size();
    bug.lay.geom(w as i32, h as i32)
}

/// Действие отчёта об ошибке поверх боя аркады из главного меню: партии нет — без сохранения; клавиши боя отпущены.
fn arcade_bug_act(
    bug: &mut screens::bug_report::Layer,
    act: Option<screens::bug_report::Act>,
    v: &mut arcade_view::ArcadeView,
    size: (f32, f32),
) {
    let Some(a) = act else { return };
    v.release_keys();
    let place = format!("{} · бой аркады из главного меню", profile::name());
    let said = bug.act(a, || screens::bug_report::meta(&place, size), None);
    println!("{said}");
}

/// Нажатие в бою аркады — окну отчёта (открытое забирает все) или `Ctrl+F10`: открыть его.
fn arcade_bug_key(
    bug: &mut screens::bug_report::Layer,
    v: &mut arcade_view::ArcadeView,
    event: &winit::event::KeyEvent,
    mods: winit::keyboard::ModifiersState,
    size: (f32, f32),
) -> bool {
    let k = &keys::of(event, mods);
    let ctrl = mods.control_key();
    let once = matches!(k, Key::Named(NamedKey::Enter | NamedKey::Escape));
    if bug.modal() && event.repeat && once {
        return true;
    }
    let act = match bug.key(k, ctrl, Instant::now()) {
        Some(a) => a,
        None if ctrl && matches!(k, Key::Named(NamedKey::F10)) => bug.start(),
        None => return false,
    };
    arcade_bug_act(bug, act, v, size);
    true
}

impl App {
    /// Звук боя аркады: выключен ключом `--mute` или нет данных — без звука.
    fn battle_audio(&self) -> audio::Audio {
        match (
            self.args.mute,
            mv_data::Vfs::open_game(&self.dir, &self.args.lang),
        ) {
            (false, Ok(vfs)) => {
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(1, |d| d.subsec_nanos());
                audio::Audio::start(vfs, self.args.music, self.args.sfx, seed)
            }
            _ => audio::Audio::off(),
        }
    }

    /// Переход между меню и игрой; `false` — открыть нечего, выход.
    fn go(&mut self, next: Next) -> bool {
        // В настройках могли сменить язык.
        if matches!(next, Next::Restart) {
            self.args.lang_from_settings();
        }
        self.arcade_bug.screen_changed();
        self.arcade_announce.screen_changed();
        // Сервер и картинки прежнего режима освобождаем до открытия новых.
        // При входе из меню передаём проигрыватель, чтобы было слышно конец щелчка
        // и плавное затухание музыки, пока загружается партия.
        let mut previous = self.mode.take();
        let mut keep_menu = None;
        if matches!(
            &next,
            Next::Launch(Launch {
                what: LaunchKind::Arcade(_),
                ..
            })
        ) && matches!(previous, Some(Mode::Menu(_)))
            && let Some(Mode::Menu(mut view)) = previous.take()
        {
            view.suspend_for_arcade(true);
            keep_menu = Some(view);
        }
        // Связь оборвалась, вход заново: окно планетарного боя идёт само и переходит в новую игру.
        let robot = match (previous.as_mut(), &next) {
            (Some(Mode::Game(s)), n) if s.lost.is_some() && n.returns() => Some(s.game.robot_out()),
            _ => None,
        };
        let menu_audio = match (previous, &next) {
            (Some(Mode::Menu(view)), Next::Launch(l))
                if !matches!(l.what, LaunchKind::Arcade(_)) =>
            {
                Some(view.into_game_audio())
            }
            _ => None,
        };
        self.mode_since = Instant::now();
        // И его картинки — из видеокарты: без этого каждая партия и каждое меню оставляли свой набор навсегда, и на
        // встроенной видеокарте память кончалась на пятом входе в меню.
        if let Some(g) = self.gfx.as_mut() {
            let old = g.set_scope(0);
            let (n, b) = if let Some(view) = keep_menu {
                self.arcade_menu = Some((old, view));
                (0, 0)
            } else {
                g.free_scope(old)
            };
            let (ln, lb) = g.live();
            eprintln!(
                "видеокарта: экран закрыт — освобождено картинок {n} ({} МБ), осталось {ln} ({} МБ)",
                b >> 20,
                lb >> 20
            );
            if matches!(next, Next::Arcades)
                && let Some((scope, mut view)) = self.arcade_menu.take()
            {
                // Режим 4: закрыть бой и показать список в этом же проходе.
                g.set_scope(scope);
                view.suspend_for_arcade(false);
                self.title = "Multiverse".into();
                if let Some(window) = &g.window {
                    window.set_title(&self.title);
                }
                self.mode = Some(Mode::Menu(view));
                self.wake = None;
                return true;
            }
            let s = g.new_scope();
            g.set_scope(s);
        }
        screens::settings::party_reset();
        let menu = |text: Option<String>| -> anyhow::Result<(Mode, String)> {
            // После партии — снова свой выбор модов; набор партии остаётся, пока лобби входит в неё.
            if !screens::party_lobby::rejoin() {
                modsync::own_set();
            }
            let mut v = open_menu_or_plain(&self.args, &self.dir, "MainForm", false)?;
            // Все тексты сюда — ошибки: окно игры с крестом.
            if let Some(t) = text {
                v.notice_error(&t);
            }
            Ok((Mode::Menu(Box::new(v)), "Multiverse".to_string()))
        };
        let mode = match next {
            Next::Launch(Launch {
                what: LaunchKind::Arcade(map),
                ..
            }) => {
                let size = form_size(&self.args);
                let audio = self.battle_audio();
                match arcade_view::ArcadeView::open(
                    &self.dir,
                    &self.args.lang,
                    &map,
                    (size.0 as i32, size.1 as i32),
                    true,
                    audio,
                ) {
                    Ok(v) => Ok((Mode::Arcade(Box::new(v)), "Multiverse — аркада".to_string())),
                    Err(e) => {
                        if let Some((scope, _)) = self.arcade_menu.take()
                            && let Some(g) = self.gfx.as_mut()
                        {
                            g.free_scope(scope);
                        }
                        menu(Some(format!("Аркадный бой не открылся: {e:#}")))
                    }
                }
            }
            Next::Launch(l) => match start_session(&self.args, &self.dir, &l, menu_audio) {
                Ok(mut s) => {
                    if let Some(k) = robot {
                        s.game.robot_in(k);
                    }
                    Ok((Mode::Game(Box::new(s)), format!("Multiverse — {}", l.pilot)))
                }
                Err(e) => menu(Some(match l.what {
                    LaunchKind::Sav(_) => format!("Сохранение не загрузилось: {e:#}"),
                    LaunchKind::New { .. } => format!("Новая игра не создалась: {e:#}"),
                    LaunchKind::Arcade(_) => format!("Аркадный бой не открылся: {e:#}"),
                    LaunchKind::Join { .. } => format!("Войти не удалось: {e:#}"),
                })),
            },
            Next::Back(b) => {
                let (l, lost) = *b;
                let LaunchKind::Join { addr, ranger } = &l.what else {
                    unreachable!("возврат — только вход в партию")
                };
                match join_session(
                    &self.args,
                    &self.dir,
                    (addr, &l.pilot, *ranger),
                    Some(lost),
                    None,
                ) {
                    Ok(mut s) => {
                        if let Some(k) = robot {
                            s.game.robot_in(k);
                        }
                        Ok((Mode::Game(Box::new(s)), format!("Multiverse — {}", l.pilot)))
                    }
                    Err(e) => menu(Some(format!("Вернуться в партию не удалось: {e:#}"))),
                }
            }
            Next::Lobby(text) => menu(None).map(|(m, t)| match m {
                Mode::Menu(mut v) => {
                    v.open_rejoin();
                    v.notice_error(&text);
                    (Mode::Menu(v), t)
                }
                m => (m, t),
            }),
            Next::Menu(text) => menu(text),
            Next::Arcades => menu(None).map(|(m, t)| match m {
                Mode::Menu(mut v) => {
                    v.open_arcade();
                    (Mode::Menu(v), t)
                }
                m => (m, t),
            }),
            Next::Restart => {
                screens::settings::live_restart();
                menu(None).map(|(m, t)| match m {
                    Mode::Menu(mut v) => {
                        v.start_reload();
                        if screens::party_lobby::rejoin() {
                            v.open_rejoin();
                        }
                        (Mode::Menu(v), t)
                    }
                    m => (m, t),
                })
            }
            Next::Score(about) => menu(None).map(|(m, t)| match m {
                Mode::Menu(mut v) => {
                    v.open_after_end(about);
                    (Mode::Menu(v), t)
                }
                m => (m, t),
            }),
            Next::Arena(b) => {
                let (link, start) = *b;
                let size = form_size(&self.args);
                let audio = self.battle_audio();
                match arcade_view::ArcadeView::open_arena(
                    &self.dir,
                    &self.args.lang,
                    link,
                    *start,
                    (size.0 as i32, size.1 as i32),
                    audio,
                ) {
                    Ok(v) => Ok((
                        Mode::Arcade(Box::new(v)),
                        "Multiverse — бой арены".to_string(),
                    )),
                    Err(e) => menu(None).map(|(m, t)| match m {
                        Mode::Menu(mut v) => {
                            v.open_arcade();
                            v.notice_error(&format!("Бой арены не открылся: {e:#}"));
                            (Mode::Menu(v), t)
                        }
                        m => (m, t),
                    }),
                }
            }
            Next::ArenaLobby(link) => menu(None).map(|(m, t)| match m {
                Mode::Menu(mut v) => {
                    v.open_arena(*link);
                    (Mode::Menu(v), t)
                }
                m => (m, t),
            }),
            Next::ArenaGone(text) => menu(None).map(|(m, t)| match m {
                Mode::Menu(mut v) => {
                    v.open_arcade();
                    v.notice_error(&text);
                    (Mode::Menu(v), t)
                }
                m => (m, t),
            }),
        };
        match mode {
            Ok((m, title)) => {
                if let Some(w) = self.gfx.as_ref().and_then(|g| g.window.as_ref()) {
                    w.set_title(&title);
                }
                self.title = title;
                self.mode = Some(m);
                true
            }
            Err(e) => {
                eprintln!("{e:#}");
                #[cfg(windows)]
                warning_box(&format!("Не удалось открыть меню.\n\n{e:#}"));
                false
            }
        }
    }
}

impl App {
    /// Шаг проверки `--cycle-sav`: меню 4 с — загрузка сейва, партия 12 с — выход в меню; после `--cycles` партий —
    /// выход из программы.
    fn cycle_step(&mut self, el: &ActiveEventLoop) -> Option<Next> {
        let mut sav = self.args.cycle_sav.clone()?;
        let mut pilot = self.args.cycle_pilot.clone();
        let landed = self.args.cycle_landed.as_ref();
        let t = self.mode_since.elapsed();
        match &mut self.mode {
            Some(Mode::Menu(_)) if t >= Duration::from_secs(4) => {
                if self.cycles_done >= self.args.cycles {
                    eprintln!("проверка видеопамяти: партий {} — конец", self.cycles_done);
                    el.exit();
                    return None;
                }
                if let Some(other) = landed.filter(|_| self.cycles_done % 2 == 1) {
                    sav = other.clone();
                    pilot = self.args.cycle_landed_pilot.clone();
                }
                self.cycle_stage = 0;
                self.cycles_done += 1;
                eprintln!("проверка видеопамяти: партия {}", self.cycles_done);
                Some(Next::Launch(Launch {
                    what: LaunchKind::Sav(sav),
                    pilot,
                }))
            }
            Some(Mode::Game(s)) if t.as_secs() >= 4 * (self.cycle_stage as u64 + 1) => {
                eprintln!(
                    "память: экран {} пик текстур {} байт",
                    s.game.cycle_screen(),
                    self.gfx.as_ref().map_or(0, gfx::Gfx::atlas_peak)
                );
                if self.cycle_stage == 2 {
                    return Some(Next::Menu(None));
                }
                if landed.is_some() && self.cycles_done % 2 == 1 {
                    if self.cycle_stage == 0 {
                        s.game.show_map()
                    } else {
                        s.game.close_map();
                        s.game.open_space_ship();
                    }
                }
                self.cycle_stage += 1;
                None
            }
            _ => None,
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        if let Some(monitor) = el.primary_monitor() {
            screens::settings::set_monitor_modes(monitor.video_modes().map(|m| {
                let size = m.size();
                (
                    size.width as i32,
                    size.height as i32,
                    m.refresh_rate_millihertz(),
                )
            }));
            if self.args.follow_display {
                self.display = Some(display::Display::new(monitor));
            }
        }
        let size = form_size(&self.args);
        let attrs = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(winit::dpi::PhysicalSize::new(size.0, size.1))
            .with_active(!self.args.no_focus);
        #[cfg(windows)]
        let attrs = with_icon(attrs);
        match el
            .create_window(attrs)
            .map(Arc::new)
            .map_err(anyhow::Error::from)
            .and_then(gfx::Gfx::new)
        {
            Ok(mut g) => {
                if let Some(d) = &mut self.display {
                    d.sync(&mut g, &mut self.args);
                } else if screens::settings::live().frame_limit {
                    let mhz = g
                        .window
                        .as_ref()
                        .and_then(|w| w.current_monitor())
                        .and_then(|m| m.refresh_rate_millihertz())
                        .unwrap_or(60_000);
                    g.present_period =
                        std::time::Duration::from_secs_f64(1000. / f64::from(mhz.max(1000)));
                }
                // Владелец лаунчера MatrixNet.
                if let Some(w) = &g.window {
                    matrixnet::launcher::set_host(w);
                }
                self.gfx = Some(g);
            }
            Err(e) => {
                eprintln!("окно: {e:#}");
                #[cfg(windows)]
                warning_box(&format!("Не удалось открыть окно игры.\n{e:#}"));
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        // Любой ввод будит окно немедленно. Время следующего такта
        // отсчитываем от начала работы, а не от окончания present.
        self.wake = None;
        let cyc = if matches!(ev, WindowEvent::RedrawRequested) {
            self.cycle_step(el)
        } else {
            None
        };
        let Some(gfx) = self.gfx.as_mut() else {
            return;
        };
        // Кадр растянут на окно: дальше все экраны считают мышь в точках кадра.
        let ev = match ev {
            WindowEvent::CursorMoved {
                device_id,
                position,
            } => WindowEvent::CursorMoved {
                device_id,
                position: gfx.window_to_frame(position.x, position.y).into(),
            },
            ev => ev,
        };
        if matches!(ev, WindowEvent::RedrawRequested) {
            self.wake = Some(Instant::now() + gfx.present_period);
        } else if matches!(
            ev,
            WindowEvent::Focused(true) | WindowEvent::Occluded(false)
        ) {
            gfx.expose();
        }
        if let Some(d) = &mut self.display {
            d.sync(gfx, &mut self.args);
            match &ev {
                WindowEvent::Focused(on) => {
                    if let Some(w) = &gfx.window {
                        d.focus(w, *on);
                    }
                    audio::active(*on, d.full());
                    if !on {
                        self.mods = Default::default();
                        match self.mode.as_mut() {
                            Some(Mode::Arcade(v)) => v.release_keys(),
                            Some(Mode::Game(s)) => {
                                s.game.arcade_release_keys();
                                s.game.release_mouse();
                            }
                            // Отпускание кнопки в чужом окне сюда не придёт.
                            Some(Mode::Menu(v)) => v.release_mouse(),
                            None => {}
                        }
                        self.cursor_at = None;
                    }
                }

                WindowEvent::MouseInput { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseWheel { .. }
                    if !d.focused =>
                {
                    return;
                }
                _ => {}
            }
        }
        // Игрок у компьютера.
        if let Some(Mode::Game(s)) = self.mode.as_mut() {
            match &ev {
                WindowEvent::MouseInput { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::Focused(true) => s.game.touch(),
                WindowEvent::RedrawRequested => s.game.touch_first(),
                _ => {}
            }
        }
        match &ev {
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed()
                    && !event.repeat
                    && !self.mods.alt_key()
                    && event.physical_key == PhysicalKey::Code(KeyCode::F9) =>
            {
                gfx.shot_pending = true;
                return;
            }
            WindowEvent::CloseRequested => {
                el.exit();
                return;
            }
            WindowEvent::Resized(s) => {
                gfx.resize(s.width, s.height);
                return;
            }
            // Окно перетащили на монитор с другим масштабом Windows: размер — точки экрана из настроек, а не
            // «логические», поэтому остаётся прежним.
            WindowEvent::ScaleFactorChanged {
                inner_size_writer, ..
            } => {
                let framed = gfx
                    .window
                    .as_ref()
                    .is_some_and(|w| w.fullscreen().is_none());
                if framed {
                    let (w, h) = form_size(&self.args);
                    let _ = inner_size_writer
                        .clone()
                        .request_inner_size(winit::dpi::PhysicalSize::new(w, h));
                }
                return;
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_at = Some((position.x as i32, position.y as i32));
            }
            WindowEvent::CursorLeft { .. } => self.cursor_at = None,
            // Окно вернулось под неподвижный курсор (`Alt+Tab`): о той же точке winit не сообщает, и первый щелчок
            // пропадал.
            #[cfg(windows)]
            WindowEvent::MouseInput { .. } if self.cursor_at.is_none() => {
                self.cursor_at = gfx.pointer().map(|(x, y)| (x as i32, y as i32));
            }
            _ => {}
        }
        let mut next = cyc;
        // Нажатие (и автоповтор) — в набор чит-кода после экрана: физическая клавиша, раскладка и
        // регистр не важны.
        let typed = match &ev {
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                Some(match event.physical_key {
                    PhysicalKey::Code(c) => format!("{c:?}"),
                    PhysicalKey::Unidentified(_) => String::new(),
                })
            }
            _ => None,
        };
        match self.mode.as_mut() {
            None => el.exit(),
            Some(Mode::Menu(view)) => {
                match ev {
                    WindowEvent::RedrawRequested => {
                        let mut draws = view.draw(gfx);
                        // Новый экран — когда его картинки готовы; до того на экране прежний кадр.
                        if !view.hold_frame() {
                            self.cursor
                                .put(el, gfx, self.cursor_at, false, "Main", &mut draws);
                            gfx.render(&draws);
                            if let Some((p, k, n)) = self.burst.as_mut() {
                                save_png(
                                    gfx,
                                    &draws,
                                    std::path::Path::new(&format!("{p}_{k:02}.png")),
                                );
                                *k += 1;
                                if *k >= *n {
                                    self.burst = None;
                                }
                            }
                        }
                        let now = Instant::now();
                        if let Some(l) = self.last {
                            self.worst_ms = self.worst_ms.max((now - l).as_secs_f64() * 1000.0);
                        }
                        self.last = Some(now);
                        self.frames += 1;
                        if self.args.form_steps.is_empty()
                            && self.burst.is_none()
                            && self.args.cycle_sav.is_none()
                            && let Some(next) = view.next_tick()
                        {
                            self.wake = Some(next);
                        }
                        if self.args.quit_ms.is_some_and(|q| view.now() >= q) {
                            let secs = view.now() as f64 / 1000.0;
                            println!(
                                "кадров {} за {:.1} с: {:.1} в секунду, худший кадр {:.0} мс",
                                self.frames,
                                secs,
                                f64::from(self.frames) / secs.max(0.001),
                                self.worst_ms
                            );
                            el.exit();
                        }
                        // Шаги `--form-steps` в окне: по одному, когда картинки загружены и пауза прошла.
                        if !self.args.form_steps.is_empty()
                            && view.settled()
                            && self.step_wait.is_none_or(|w| now >= w)
                        {
                            let s = self.args.form_steps.remove(0);
                            self.step_wait = None;
                            let mut done = true;
                            if let Some(b) = s.strip_prefix("burst:") {
                                let (p, n) = b.rsplit_once(':').unwrap_or((b, "10"));
                                self.burst = Some((p.to_string(), 0, n.parse().unwrap_or(10)));
                            } else if let Some(p) = s.strip_prefix("play:") {
                                // `play:<условие>:<предел>` — голос за первый ответ квеста комнаты раз в 400 мс, пока
                                // условие не выполнится (не больше предела голосов).
                                let (c, n) = p.rsplit_once(':').unwrap_or((p, "200"));
                                let n: u32 = n.parse().unwrap_or(200);
                                if !view.until(c) && n > 0 {
                                    view.step("vote", &mut self.step_wait);
                                    self.args
                                        .form_steps
                                        .insert(0, format!("play:{c}:{}", n - 1));
                                    self.step_wait =
                                        Some(now + std::time::Duration::from_millis(400));
                                    done = false;
                                }
                            } else if let Some(c) = s.strip_prefix("until:") {
                                // `until:<условие>` — ждать (лобби арены: `players2`, `ready`, `nofight`).
                                if !view.until(c) {
                                    self.args.form_steps.insert(0, s.clone());
                                    self.step_wait =
                                        Some(now + std::time::Duration::from_millis(100));
                                    done = false;
                                }
                            } else {
                                match s.strip_prefix("shot:") {
                                    Some(p) => save_png(gfx, &draws, std::path::Path::new(p)),
                                    None => view.step(&s, &mut self.step_wait),
                                }
                            }
                            if done {
                                println!("шаг {s}: {}", view.state());
                            }
                        }
                        if let Some(l) = view.take_launch() {
                            next = Some(Next::Launch(l));
                        }
                        if let Some((l, s)) = view.take_arena() {
                            next = Some(Next::Arena(Box::new((l, s))));
                        }
                        if view.take_restart() {
                            next = Some(Next::Restart);
                        }
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        view.mouse_move(position.x as i32, position.y as i32)
                    }
                    WindowEvent::MouseInput {
                        state,
                        button: MouseButton::Left,
                        ..
                    } => {
                        // Экран мог смениться после прошлого щелчка: кнопка под мышью — заново, иначе повторный
                        // щелчок без сдвига мыши мимо (как в обычной игре, щелчки подряд по одной кнопке проходят).
                        if let Some((x, y)) = self.cursor_at {
                            forms::input::quiet(|| view.mouse_move(x, y));
                        }
                        view.set_mods(self.mods.control_key(), self.mods.shift_key());
                        match state {
                            ElementState::Pressed => view.mouse_down(),
                            ElementState::Released => view.mouse_up(),
                        }
                        if let Some((x, y)) = self.cursor_at {
                            forms::input::quiet(|| view.mouse_move(x, y));
                        }
                    }
                    WindowEvent::MouseWheel { delta, .. } => {
                        let lines = match delta {
                            MouseScrollDelta::LineDelta(_, y) => y.round() as i32,
                            MouseScrollDelta::PixelDelta(p) => (p.y / 40.0).round() as i32,
                        };
                        view.wheel(lines);
                    }
                    WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                        let held = event.repeat
                            && matches!(
                                event.physical_key,
                                PhysicalKey::Code(
                                    KeyCode::Escape | KeyCode::Enter | KeyCode::Space
                                )
                            );
                        if let PhysicalKey::Code(c) = event.physical_key
                            && !held
                        {
                            let m = self.mods;
                            let key = keys::of(&event, m);
                            let text = match &key {
                                Key::Character(s) => s.to_string(),
                                _ => String::new(),
                            };
                            view.set_mods(m.control_key(), m.shift_key());
                            if view.bug_key(&key, m.control_key()) {
                                return;
                            }
                            view.key(
                                &format!("{c:?}"),
                                &text,
                                m.control_key() || m.shift_key() || m.alt_key(),
                            );
                        }
                    }
                    _ => {}
                }
                if view.quit() {
                    el.exit();
                }
            }
            Some(Mode::Arcade(v)) => {
                match ev {
                    WindowEvent::RedrawRequested => {
                        static TRACE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
                            std::env::var_os("MV_PRESENT_TRACE").is_some()
                        });
                        let start = TRACE.then(Instant::now);
                        let mut draws = v.draw(gfx);
                        if let Some(t) = start {
                            eprintln!(
                                "arcade_us {} {} {}",
                                v.now_ms(),
                                v.camera().2,
                                t.elapsed().as_micros()
                            );
                        }
                        if v.take_corner() && !self.hands_off {
                            cursor_corner(gfx);
                        }
                        for a in self.arcade_bug.step(gfx, &|p: &str| v.read_path(p)) {
                            arcade_bug_act(&mut self.arcade_bug, Some(a), v, gfx.size());
                        }
                        v.hold = self.arcade_bug.modal();
                        let place = screens::announce::Place::Party;
                        self.arcade_announce.draw(gfx, &mut draws, place);
                        self.arcade_bug.draw(gfx, &mut draws, true);
                        self.cursor
                            .put(el, gfx, self.cursor_at, false, "Main", &mut draws);
                        gfx.render(&draws);
                        arcade_step(
                            &mut self.args.form_steps,
                            &mut self.step_wait,
                            v,
                            gfx,
                            &draws,
                        );
                    }
                    WindowEvent::CursorMoved { position, .. } => {
                        let at = (position.x as i32, position.y as i32);
                        let g = arcade_bug_geom(&self.arcade_bug, gfx);
                        self.arcade_bug.hover(&g, at.0, at.1, true);
                        self.arcade_announce.hover(at.0, at.1);
                        if !self.arcade_bug.modal() {
                            v.mouse_move(at.0, at.1)
                        }
                    }
                    WindowEvent::MouseWheel { delta, .. } if self.arcade_bug.modal() => {
                        self.arcade_bug.wheel(match delta {
                            MouseScrollDelta::LineDelta(_, y) => y,
                            MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                        });
                    }
                    WindowEvent::MouseInput {
                        state,
                        button: MouseButton::Left,
                        ..
                    } => {
                        if let Some((x, y)) = self.cursor_at {
                            let g = arcade_bug_geom(&self.arcade_bug, gfx);
                            let bug = &mut self.arcade_bug;
                            let (taken, act) = match state {
                                ElementState::Pressed => (bug.mouse_down(&g, x, y, true), None),
                                ElementState::Released => bug.mouse_up(&g, x, y, Instant::now()),
                            };
                            arcade_bug_act(bug, act, v, gfx.size());
                            let note = &mut self.arcade_announce;
                            let taken = taken
                                || match state {
                                    ElementState::Pressed => note.mouse_down(x, y),
                                    ElementState::Released => note.mouse_up(x, y),
                                };
                            if taken {
                                return;
                            }
                        }
                        if let Some((x, y)) = self.cursor_at {
                            forms::input::quiet(|| v.mouse_move(x, y));
                        }
                        match state {
                            ElementState::Pressed => v.mouse_down(),
                            ElementState::Released => v.mouse_up(),
                        }
                        if let Some((x, y)) = self.cursor_at {
                            forms::input::quiet(|| v.mouse_move(x, y));
                        }
                    }
                    // Ввод боя: нажатие без повторов и отпускание — флаги клавиш.
                    WindowEvent::KeyboardInput { event, .. } => {
                        if event.state.is_pressed()
                            && arcade_bug_key(
                                &mut self.arcade_bug,
                                v,
                                &event,
                                self.mods,
                                gfx.size(),
                            )
                        {
                            return;
                        }
                        if let PhysicalKey::Code(c) = event.physical_key {
                            let code = format!("{c:?}");
                            if !event.state.is_pressed() {
                                v.key_up(&code);
                            } else if !event.repeat {
                                let text = match &keys::of(&event, self.mods) {
                                    Key::Character(s) => s.to_string(),
                                    _ => String::new(),
                                };
                                let m = self.mods;
                                if code == "KeyK" && m.alt_key() && m.control_key() && m.shift_key()
                                {
                                    v.menu_debug('K');
                                } else {
                                    v.key(&code, &text, m.shift_key(), m.control_key());
                                }
                            }
                        }
                    }
                    _ => {}
                }
                if v.quit() {
                    next = Some(match v.take_arena() {
                        Some((link, None)) => Next::ArenaLobby(Box::new(link)),
                        Some((_, Some(text))) => Next::ArenaGone(text),
                        None => Next::Arcades,
                    });
                }
            }
            Some(Mode::Game(s)) => match ev {
                WindowEvent::RedrawRequested => {
                    if let Some(err) = s.poll() {
                        next = Some(Next::Menu(Some(err)));
                    } else if let Some(n) = s.try_rejoin() {
                        next = Some(n);
                    } else {
                        self.stats.tick(&mut s.game);
                        let t0 = Instant::now();
                        let mut draws = s.game.draw(gfx);
                        if s.game.take_corner() && !self.args.clicked {
                            cursor_corner(gfx);
                        }
                        let kind = s.game.cursor_kind(gfx);
                        // Шаги без рук двигают мышь игры — курсор там же, чтобы снимок показывал его.
                        let at = if s.game.cursor_off() {
                            None
                        } else if self.args.clicked {
                            Some(s.game.mouse_at())
                        } else {
                            self.cursor_at
                        };
                        let soft = self.args.clicked;
                        // Пустой кадр (ещё нечего рисовать) и кадр с недогруженными картинками нового экрана не
                        // показываются: на экране остаётся прежний — без чёрной вспышки.
                        let hold = draws.is_empty() || s.game.hold_frame();
                        self.cursor.put(el, gfx, at, soft, &kind, &mut draws);
                        let t1 = Instant::now();
                        if !hold {
                            gfx.render(&draws);
                            s.game.frame_presented();
                            if turn_bench::active() {
                                turn_bench::tick(s);
                            }
                        }
                        // Справка из меню игры сворачивает окно.
                        if std::mem::take(&mut s.game.minimize_req)
                            && let Some(w) = gfx.window.as_ref()
                        {
                            w.set_minimized(true);
                        }
                        let (im, tx, txms) = s.game.take_frame_work();
                        self.stats.prev = (
                            im,
                            tx,
                            txms,
                            t1.duration_since(t0).as_secs_f64() * 1000.0,
                            t1.elapsed().as_secs_f64() * 1000.0,
                        );
                        if after_frame(
                            &mut self.args,
                            &self.stats,
                            gfx,
                            &mut s.game,
                            &draws,
                            &mut self.shot_since,
                        ) {
                            el.exit();
                        }
                        if s.game.exit_to_menu {
                            // «Загрузить» из меню игры — сразу новая партия, иначе главное меню.
                            next = Some(match (s.game.load_after.take(), s.game.end_menu.take()) {
                                (Some(l), _) => Next::Launch(l),
                                (None, Some(about)) => Next::Score(about),
                                (None, None) => Next::Menu(s.game.closed.take()),
                            });
                        }
                    }
                }
                WindowEvent::CursorMoved { position, .. } => {
                    s.game.mouse_move(position.x as f32, position.y as f32)
                }
                WindowEvent::CursorLeft { .. } => s.game.mouse_out(),
                WindowEvent::ModifiersChanged(m) => {
                    let st = m.state();
                    s.game
                        .set_mods(st.alt_key(), st.control_key(), st.shift_key());
                }
                WindowEvent::MouseInput { state, button, .. } => match (button, state) {
                    // Кнопка под мышью — заново перед нажатием (экран мог смениться). После отпускания — нет: у обычной игры
                    // наведение и подсказка новой формы появляются только при движении мыши.
                    (MouseButton::Left, ElementState::Pressed) => {
                        if let Some((x, y)) = self.cursor_at {
                            forms::input::quiet(|| s.game.mouse_move(x as f32, y as f32));
                        }
                        s.game.left_press(gfx)
                    }
                    (MouseButton::Left, ElementState::Released) => {
                        s.game.left_release();
                    }
                    (MouseButton::Right, st) => s.game.right(gfx, st == ElementState::Pressed),
                    _ => {}
                },
                WindowEvent::MouseWheel { delta, .. } => match delta {
                    MouseScrollDelta::LineDelta(_, y) => s.game.wheel_lines(y),
                    MouseScrollDelta::PixelDelta(p) => s.game.wheel_lines(p.y as f32 / 60.0),
                },
                // Бой аркады партии: нажатие без повторов и отпускание — по коду клавиши.
                WindowEvent::KeyboardInput { event, .. } if s.game.in_arcade() => {
                    if event.repeat && event.state.is_pressed() {
                        s.game.arcade_key_repeat();
                    } else if let PhysicalKey::Code(c) = event.physical_key {
                        let text = match &keys::of(&event, self.mods) {
                            Key::Character(t) => t.to_string(),
                            _ => String::new(),
                        };
                        s.game
                            .arcade_key(&format!("{c:?}"), &text, event.state.is_pressed());
                    }
                }
                WindowEvent::KeyboardInput { event, .. }
                    if event.repeat && event.state.is_pressed() =>
                {
                    s.game.chat_repeat(&keys::of(&event, self.mods))
                }
                WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                    let down = event.state == ElementState::Pressed;
                    let key = keys::of(&event, self.mods);
                    s.game.arrow(&key, down);
                    s.game.card_key(&key, down);
                    // `Num 0` / `Num .` — подбор предметов: по коду клавиши цифрового блока.
                    let pad = match event.physical_key {
                        PhysicalKey::Code(KeyCode::Numpad0) => Some(false),
                        PhysicalKey::Code(KeyCode::NumpadDecimal) => Some(true),
                        _ => None,
                    };
                    let taken = down && pad.is_some_and(|all| s.game.pickup_key(all));
                    if down && !taken {
                        s.game.set_phys_key(match event.physical_key {
                            PhysicalKey::Code(c) => Some(format!("{c:?}")),
                            _ => None,
                        });
                        s.game.key(&key);
                    }
                }
                _ => {}
            },
        }
        if let Some(code) = typed {
            let m = self.mods;
            match self.mode.as_mut() {
                Some(Mode::Game(s)) => s.game.cheat_key(&code),
                Some(Mode::Menu(view))
                    if cheat::armed(m.control_key(), m.shift_key(), m.alt_key()) =>
                {
                    view.cheat_key(&code)
                }
                _ => {}
            }
        }
        if let Some(d) = &mut self.display {
            d.sync(gfx, &mut self.args);
            if let Some(w) = &gfx.window {
                d.tick(w, gfx.framed());
            }
        }
        if let Some(n) = next
            && !self.go(n)
        {
            el.exit();
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if let (Some(d), Some(w)) = (
            &self.display,
            self.gfx.as_ref().and_then(|g| g.window.as_ref()),
        ) {
            d.restore(w);
        }
        // Достижения, которые так и не дождались файла профиля.
        screens::achievements::profile_retry(true);
        // Обновление установлено — новая копия сейчас, до разбора окна и видеокарты (с любого пути окна: меню, игра,
        // `--join`).
        selfupdate::relaunch_if_requested();
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        // Накопившиеся сообщения окна разобраны — следующий проход.
        forms::input::next_pass();
        if let Some(Mode::Arcade(v)) = &self.mode
            && let Some(next) = v.next_redraw()
            && next > Instant::now()
        {
            el.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(next));
            return;
        }
        let limit = self.gfx.as_ref().and_then(gfx::Gfx::next_present);
        if let Some(next) = self.wake.max(limit)
            && next > Instant::now()
        {
            el.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(next));
            return;
        }
        el.set_control_flow(winit::event_loop::ControlFlow::Wait);
        if let Some(w) = self.gfx.as_ref().and_then(|g| g.window.as_ref()) {
            w.request_redraw();
        }
    }
}

/// Окно на весь запуск: начинается с меню или с игры.
fn run_window(args: Args, dir: PathBuf, mode: Mode, title: String) -> anyhow::Result<()> {
    let el = EventLoop::new()?;
    let mut app = App {
        wake: None,
        display: None,
        hands_off: !args.form_steps.is_empty(),
        args,
        dir,
        stats: FrameStats::default(),
        shot_since: None,
        gfx: None,
        mode: Some(mode),
        arcade_menu: None,
        title,
        mods: Default::default(),
        frames: 0,
        worst_ms: 0.0,
        last: None,
        cursor: cursor::GameCursor::new(None),
        cursor_at: None,
        step_wait: None,
        arcade_bug: Default::default(),
        arcade_announce: Default::default(),
        burst: None,
        mode_since: Instant::now(),
        cycles_done: 0,
        cycle_stage: 0,
    };
    let res = match &app.mode {
        Some(Mode::Menu(view)) => Some(view.shared_res()),
        _ => forms::res::Res::open(&app.dir, &app.args.lang),
    };
    app.cursor = cursor::GameCursor::new(res);
    el.run_app(&mut app)?;
    Ok(())
}

impl Args {
    /// Язык из настроек игрока, если ключа `--lang` не было.
    fn lang_from_settings(&mut self) {
        if self.lang_own {
            self.lang = screens::settings::chosen_lang().unwrap_or_else(|| "Rus".into());
        }
        if let Some(game) = &self.game {
            screens::mods::select_language(game, &self.lang);
        }
    }

    /// Цикл партии один для прямого входа и «Войти»: без окна заголовка нет.
    fn game_title(&self) -> Option<String> {
        if self.headless {
            return None;
        }
        let name = self.name();
        Some(if self.join.is_some() {
            format!("Multiverse — {name}")
        } else {
            format!("Multiverse — {name}")
        })
    }

    fn name(&self) -> String {
        self.name.clone().unwrap_or_default()
    }
}

#[cfg(windows)]
fn no_game_box() {
    let setup = std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.join("MultiverseSetup.exe")))
        .filter(|p| p.is_file());
    if setup.is_some_and(|p| std::process::Command::new(p).spawn().is_ok()) {
        return;
    }
    warning_box(
        "Не найдена папка игры «Космические рейнджеры HD: Революция».\n\nСначала запустите \
                  MultiverseSetup.exe в этой папке: он найдёт игру и запомнит её.",
    );
}
#[cfg(windows)]
fn warning_box(msg: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let text = w(msg);
    let caption = w("Multiverse");
    // SAFETY: строки оканчиваются нулём и живут до возврата; окно без владельца. MB_ICONWARNING = 0x30.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), 0x30);
    }
}

/// Запуск двойным щелчком (консоль создана только для клиента): консоль закрыть, вывод — в журнал
/// `Документы\Multiverse\mv-client.log`, как у обычной игры. Из терминала и из скриптов (консоль общая, вывод
/// перенаправлен) — ничего не менять. `true` — запуск двойным щелчком.
#[cfg(windows)]
fn detach_console() -> bool {
    use std::os::windows::io::IntoRawHandle;
    unsafe extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
        fn SetStdHandle(which: u32, h: *mut std::ffi::c_void) -> i32;
    }
    const STD_OUTPUT: u32 = -11i32 as u32;
    const STD_ERROR: u32 = -12i32 as u32;
    let mut ids = [0u32; 4];
    // SAFETY: буфер на 4 записи, длина передана.
    if unsafe { GetConsoleProcessList(ids.as_mut_ptr(), 4) } != 1 {
        return false;
    }
    if let Some(dir) = screens::main_menu::profile_dir()
        && std::fs::create_dir_all(&dir).is_ok()
        && let Ok(f) = {
            rotate_logs(&dir);
            std::fs::File::create(dir.join("mv-client.log"))
        }
    {
        screens::bug_report::own_log(&dir.join("mv-client.log"));
        let h = f.into_raw_handle();
        // SAFETY: дескриптор файла открыт и больше никем не закрывается — живёт до конца процесса.
        unsafe {
            SetStdHandle(STD_OUTPUT, h);
            SetStdHandle(STD_ERROR, h);
        }
    }
    // SAFETY: отсоединиться от своей консоли можно в любой момент.
    unsafe {
        FreeConsole();
    }
    true
}

const LOG_KEEP: u32 = 9;

/// Значок окна — из самой программы: его вшивает сборка комплекта. Сборка не из комплекта
/// — без значка.
#[cfg(windows)]
fn with_icon(attrs: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
    let icon = |px: u32| {
        let size = winit::dpi::PhysicalSize::new(px, px);
        winit::window::Icon::from_resource(1, Some(size)).ok()
    };
    attrs.with_window_icon(icon(32)).with_taskbar_icon(icon(48))
}

fn rotate_logs(dir: &Path) {
    let name = |i: u32| match i {
        0 => dir.join("mv-client.log"),
        i => dir.join(format!("mv-client.{i}.log")),
    };
    for i in (0..LOG_KEEP).rev() {
        let (from, to) = (name(i), name(i + 1));
        if from.exists() {
            // Windows не переименовывает поверх существующего файла.
            let _ = std::fs::remove_file(&to);
            let _ = std::fs::rename(&from, &to);
        }
    }
}

/// Журнал своего сервера (входы, чат, сохранения, ошибки) — в тот же вывод, что и клиент: без этого строки `mv_server`
/// хоста терялись. Шумные крейты графики — только предупреждения.
fn log() -> impl tracing_subscriber::util::SubscriberInitExt {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        // Записать не вышло (на диске нет места) — строки нет. Иначе о неудаче пишет `eprintln!` самой библиотеки, а он
        // тогда паникует: партия гибнет с первой строкой своего сервера.
        .log_internal_errors(false)
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new(
                    // Vulkan под Linux на каждом кадре пишет «Suboptimal present»: журнал игрока упирался в предел
                    // за 15 минут.
                    "info,wgpu=warn,wgpu_core=warn,wgpu_hal=warn,wgpu_hal::vulkan=error,\
                     wgpu_hal::vulkan::instance=warn,naga=warn",
                )
            }),
        )
        .finish()
}

fn main() -> anyhow::Result<()> {
    // Первым — чтобы освободиться последним: сохранения партий, из которых игрок вышел, доходят и после окна.
    let _leaving = leaving::AtExit;
    screens::bug_report::started();
    #[cfg(windows)]
    let clicked = detach_console();
    // Обновление с сервера: своя программа — до замены файлов; прежние файлы прошлой замены — прочь.
    selfupdate::init();
    let _ = log().try_init();
    let mut args = Args::parse();
    let dir = match &args.game {
        Some(g) => g.clone(),
        None => match mv_data::find_game_dir() {
            Some(d) => d,
            None => {
                // Двойной щелчок до установки: вывод ушёл в журнал — сказать игроку окном (`README.txt`, «УСТАНОВКА»).
                #[cfg(windows)]
                if clicked {
                    no_game_box();
                }
                anyhow::bail!(
                    "нет папки игры: --game, MV_GAME_DIR или game.txt рядом с программой"
                );
            }
        },
    };
    args.game = Some(dir.clone());
    args.lang_own = args.lang.is_empty();
    args.lang_from_settings();
    mv_data::install::set_client_game(&dir);
    save_copy::init(&dir, &args.lang);
    // Набор модов движка: выбор окна «Моды» своей папки, не `ModCFG.txt` установки; `MV_MODS` перекрывает.
    if std::env::var_os("MV_MODS").is_none() {
        mv_data::install::set_mods(Some(screens::mods::startup_choice(&dir)));
    }
    // Настройки игрока: громкость, скроллинг, слоты, заставки… и размер окна.
    screens::settings::live_init(&dir);
    if (!args.headless || std::env::var_os("MV_PROFILE_DIR").is_some())
        && let Some(p) = screens::main_menu::profile_dir()
    {
        assets::cache::enable(&p);
        screens::achievements::profile_retry(false);
    }
    let _ = gfx::GPU_LIMITS.set(args.gpu_limits);
    let _ = gfx::DRIVER.set(
        args.gpu
            .unwrap_or_else(|| gfx::Driver::from_setting(screens::settings::live().gpu)),
    );
    mod_util::set_game(&dir);
    let menu = args.form.is_none()
        && args.name.is_none()
        && args.join.is_none()
        && args.cycle_sav.is_none()
        && !args.headless;
    if menu && std::env::var_os("MV_MODS").is_none() {
        modsync::startup(&dir, screens::settings::server());
    }
    // Новая версия программы — в фоне; есть — вопрос окном в главном меню.
    if menu {
        selfupdate::startup(selfupdate::servers(screens::settings::server()));
        // Прерванный первый запуск MatrixNet — доделать до того, как понадобится планетарный бой.
        matrixnet::prepare::at_start(&dir);
    }
    gfx::prepare();
    display::initial(&mut args);
    if let Some(file) = &args.arcade_preview {
        let size = form_size(&args);
        return arena::preview(&dir, &args.lang, file, args.shot.as_deref(), size);
    }
    // Экран без сервера (`--form`) или, без имени игрока, главное меню.
    let screen = args
        .form
        .clone()
        .or_else(|| args.name.is_none().then(|| "MainForm".to_string()));
    if let Some(screen) = screen {
        let intro = args.form.is_none();
        if args.headless {
            return run_form_headless(&mut args, &dir, &screen, intro);
        }
        let view = match open_menu_or_plain(&args, &dir, &screen, intro) {
            Ok(v) => v,
            Err(e) => {
                #[cfg(windows)]
                if clicked {
                    warning_box(&format!("Не удалось открыть данные игры.\n\n{e:#}"));
                }
                return Err(e);
            }
        };
        let title = if screen == "MainForm" {
            "Multiverse".to_string()
        } else {
            format!("Multiverse — экран {screen}")
        };
        let r = run_window(args, dir, Mode::Menu(Box::new(view)), title);
        // Обновление установлено и окно закрыто — та же программа (уже новая) с теми же ключами.
        selfupdate::relaunch_if_requested();
        return r;
    }
    let name = args.name();
    let mut s = if let Some(addr) = args.join.clone() {
        join_session(
            &args,
            &dir,
            (&addr, &name, mv_proto::NewRanger::default()),
            None,
            None,
        )?
    } else {
        let pending = load_pending(&args, &dir, &name, None)?;
        screens::settings::party_join();
        turn_bench::init(&args.server);
        let net = net::start(args.server.clone(), name.clone());
        let mut game = make_game(&args, &name, &net, pending);
        game.server_addr = args.server.clone();
        Session {
            game,
            net,
            host: None,
            rejoin: None,
            turn_copies: Default::default(),
            first_error: None,
            lost: None,
            back: None,
            hub: None,
        }
    };
    // Прямой вход в партию. Пока ищется адаптер, можно принять мир
    // и запустить фоновое чтение картинок звезды. На сеть не ждём:
    // при готовом адаптере сразу переходим к обычному циклу кадров.
    while gfx::searching() && !s.game.welcomed() {
        if let Some(e) = s.poll() {
            s.first_error = Some(e);
            break;
        }
        if !s.game.welcomed() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    match args.game_title() {
        None => run_game_headless(&mut args, &mut s).map(|_| ()),
        Some(title) => run_window(args, dir, Mode::Game(Box::new(s)), title),
    }
}

#[cfg(windows)]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;
