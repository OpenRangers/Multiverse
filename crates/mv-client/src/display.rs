use crate::{
    Args,
    battle_screen::{self, Hold},
    gfx::Gfx,
    screens::settings::{self, Live},
};
use std::time::{Duration, Instant};

/// Сколько фокус может пробыть у чужого окна, пока открыт лаунчер MatrixNet, прежде чем игра свернётся ([`Display::tick`]):
/// миг смены активного окна — не уход игрока в другую программу.
const FOREIGN_MS: u64 = 600;
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    monitor::MonitorHandle,
    window::{CursorGrabMode, Fullscreen, Window},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mode {
    size: (u32, u32),
    full: bool,
    hz: u32,
    auto: bool,
    /// В настройках — оконный режим (`Window`): окно во весь экран не держит курсор и не сворачивается.
    window: bool,
}

impl Mode {
    /// Во весь экран точка в точку: «авто» или оконный режим размером с рабочий стол.
    fn borderless(&self, desktop: (u32, u32)) -> bool {
        self.full && (self.auto || (self.window && self.size == desktop))
    }

    fn stretched(&self, desktop: (u32, u32)) -> bool {
        self.full && self.size.0 <= desktop.0 && self.size.1 <= desktop.1
    }

    /// Курсор — в пределах окна: только полноэкранный режим настроек. Оконный режим во весь экран (разрешение «авто»)
    /// курсор отпускает — на второй монитор.
    fn confines(&self) -> bool {
        self.full && !self.window
    }

    /// Потеря фокуса — свернуть окно и вернуть рабочий стол: полноэкранный режим, кроме оконного во весь экран.
    fn minimizes(&self, desktop: (u32, u32)) -> bool {
        self.full && !(self.window && self.borderless(desktop))
    }
}

fn choose(l: Live, desktop: (u32, u32)) -> Mode {
    let (w, h) = l.video_mode;
    let auto = w < 1024 || h < 720;
    let size = if auto { desktop } else { (w as u32, h as u32) };
    Mode {
        size,
        full: !l.window || size.1 >= desktop.1,
        hz: if auto { 0 } else { l.refresh_hz },
        auto,
        window: l.window,
    }
}

pub(super) fn initial(args: &mut Args) {
    if args.width != 0 && args.height != 0 {
        return;
    }
    let defaults = (1280, 720);
    if args.headless || args.autoplay.is_some() {
        (args.width, args.height) = defaults;
    } else {
        args.follow_display = true;
        (args.width, args.height) =
            choose(settings::live(), crate::screen_size().unwrap_or(defaults)).size;
    }
}

pub(super) struct Display {
    monitor: MonitorHandle,
    desktop: (u32, u32),
    desktop_hz: u32,
    selected: Option<Mode>,
    target: Option<Fullscreen>,
    generation: u32,
    pub focused: bool,
    /// Фокус ушёл к лаунчеру MatrixNet поверх окна: окно не свернули (уйдёт фокус к чужой программе —
    /// свернём в [`Display::tick`]).
    held: bool,
    /// Экран отдан планетарному бою ([`battle_screen`]): окно свёрнуто, пока бой идёт.
    lent: bool,
    /// С какого мига активное окно — чужой программы (пока [`Display::held`]): сворачиваем, если дольше [`FOREIGN_MS`].
    foreign_since: Option<Instant>,
    interval: Duration,
}

impl Display {
    pub fn new(monitor: MonitorHandle) -> Self {
        let s = monitor.size();
        let hz = monitor.refresh_rate_millihertz().unwrap_or(50_000);
        Self {
            monitor,
            desktop: (s.width, s.height),
            desktop_hz: hz,
            selected: None,
            target: None,
            generation: u32::MAX,
            focused: true,
            held: false,
            lent: false,
            foreign_since: None,
            interval: Duration::ZERO,
        }
    }

    /// Полноэкранный режим настроек (`Window=False`).
    pub fn full(&self) -> bool {
        self.selected.is_some_and(|m| m.confines())
    }

    pub fn sync(&mut self, gfx: &mut Gfx, args: &mut Args) {
        let generation = settings::options_gen();
        if self.generation == generation {
            return;
        }
        self.generation = generation;
        let l = settings::live();
        gfx.sync_video(l.vsync, l.triple);
        let Some(w) = gfx.window.clone() else {
            return;
        };
        let w = &*w;
        let mut mode = choose(l, self.desktop);
        if self.selected != Some(mode) {
            let mut full = None;
            let mut hz = self.desktop_hz;
            let mut canvas = None;
            if mode.borderless(self.desktop) || mode.stretched(self.desktop) {
                canvas = (!mode.borderless(self.desktop)).then_some(mode.size);
                full = Some(Fullscreen::Borderless(Some(self.monitor.clone())));
            } else if mode.full {
                let matching = self
                    .monitor
                    .video_modes()
                    .filter(|m| (m.size().width, m.size().height) == mode.size);
                let best = matching.max_by_key(|m| {
                    let rate = m.refresh_rate_millihertz();
                    (
                        mode.hz != 0 && (rate + 500) / 1000 == mode.hz,
                        rate,
                        m.bit_depth(),
                    )
                });
                if let Some(m) = best {
                    hz = m.refresh_rate_millihertz();
                    full = Some(Fullscreen::Exclusive(m));
                } else {
                    // Неподдерживаемый режим — первая доступная пара для окна.
                    let fallback = self
                        .monitor
                        .video_modes()
                        .map(|m| (m.size().width, m.size().height))
                        .filter(|&(x, y)| x >= 1024 && y >= 720 && y < self.desktop.1)
                        .min()
                        .unwrap_or((1024, 720));
                    eprintln!(
                        "нет полноэкранного режима {:?}, окно {fallback:?}",
                        mode.size
                    );
                    mode.size = fallback;
                    mode.full = false;
                }
            }
            if let Err(e) = gfx.check_size(mode.size) {
                eprintln!("режим экрана не изменён: {e}");
                return;
            }
            battle_screen::hold(match &full {
                None => Hold::Free,
                Some(Fullscreen::Borderless(_)) => Hold::Cover,
                Some(Fullscreen::Exclusive(_)) => Hold::Exclusive,
            });
            self.target = full;
            self.selected = Some(mode);
            gfx.set_canvas(canvas);
            (args.width, args.height) = mode.size;
            if self.focused || self.target.is_none() {
                w.set_fullscreen(self.target.clone());
            }
            w.set_decorations(!mode.full && l.caption);
            w.set_resizable(false);
            if !mode.full {
                let _ = w.request_inner_size(PhysicalSize::new(mode.size.0, mode.size.1));
                let base = self.monitor.position();
                let (x, y) = l.position.unwrap_or((
                    base.x + (self.desktop.0 as i32 - mode.size.0 as i32) / 2,
                    base.y + (self.desktop.1 as i32 - mode.size.1 as i32) / 2,
                ));
                if let (Ok(inner), Ok(outer)) = (w.inner_position(), w.outer_position()) {
                    w.set_outer_position(PhysicalPosition::new(
                        x + outer.x - inner.x,
                        y + outer.y - inner.y,
                    ));
                }
            }
            self.grab(w);
            self.interval = period(hz, l.frame_limit);
            gfx.present_period = self.interval;
            eprintln!(
                "экран {mode:?}, {}, развёртка {hz} мГц, период {:?}",
                match (&self.target, canvas) {
                    (Some(Fullscreen::Exclusive(_)), _) => "режим монитора".to_string(),
                    (Some(_), Some(c)) if c != self.desktop =>
                        format!("растянут на {:?}", self.desktop),
                    (Some(_), _) => "точка в точку".to_string(),
                    (None, _) => "окно".to_string(),
                },
                self.interval
            );
        }
    }

    fn grab(&self, w: &Window) {
        let confines = self.selected.is_some_and(|m| m.confines());
        let grab = if self.focused && self.target.is_some() && confines {
            CursorGrabMode::Confined
        } else {
            CursorGrabMode::None
        };
        if let Err(e) = w.set_cursor_grab(grab) {
            eprintln!("границы курсора: {e}");
        }
    }

    fn minimize(&self, w: &Window) {
        self.grab(w);
        println!("окно свёрнуто: фокус у другой программы или экран — бою");
        // Только эксклюзивный режим меняет разрешение монитора. Выход из
        // безрамочного режима на Windows даёт лишний размер окна с рамкой.
        if matches!(self.target, Some(Fullscreen::Exclusive(_))) {
            w.set_fullscreen(None);
        }
        if w.is_minimized() != Some(true) {
            w.set_minimized(true);
        }
    }

    pub fn focus(&mut self, w: &Window, on: bool) {
        if self.focused == on {
            return;
        }
        self.focused = on;
        let minimizes = self.selected.is_some_and(|m| m.minimizes(self.desktop));
        if self.target.is_some() && minimizes {
            // Лаунчер MatrixNet поверх окна забирает фокус: окно не сворачивается (лаунчер — его
            // собственность и пропал бы вместе с ним), режим экрана остаётся.
            if !on && crate::matrixnet::launcher::open() {
                self.held = true;
                self.grab(w);
                return;
            }
            if on {
                // После лаунчера — режим заново: пока чужое окно лаунчера было поверх, система вернула экрану родной
                // режим, а winit тот же режим
                // повторно не ставит — сперва из полного экрана.
                let lost = std::mem::take(&mut self.held)
                    && matches!(&self.target, Some(Fullscreen::Exclusive(m)) if self.monitor.size() != m.size());
                if lost {
                    w.set_fullscreen(None);
                }
                w.set_fullscreen(self.target.clone());
            } else {
                self.minimize(w);
                return;
            }
        }
        self.grab(w);
    }

    /// Каждый кадр: фокус отдан лаунчеру MatrixNet, а теперь у чужой программы (или лаунчер закрылся,
    /// а фокус не вернулся) — свернуть, как свернули бы без лаунчера: окно игры со сменой разрешения — «поверх всех», и
    /// вместе с лаунчером закрыло бы всё. Лаунчер — собственность окна и прячется вместе с ним.
    ///
    /// Не сразу: фокус у чужого окна дольше [`FOREIGN_MS`]. Когда закрывается активное окно (конец боя лаунчера), система
    /// может на миг отдать фокус чужому окну — от такого мига игра сворачивалась и прятала лаунчер.
    ///
    /// `frame` — кадр в окне, когда по краям полосы ([`Gfx::framed`]).
    pub fn tick(&mut self, w: &Window, frame: Option<(u32, u32, u32, u32)>) {
        use crate::matrixnet::launcher;
        self.lend(w);
        #[cfg(windows)]
        if let Some(frame) = frame {
            self.hold_mouse(w, frame);
        }
        #[cfg(not(windows))]
        let _ = frame;
        if !self.held || launcher::foreground_ours() {
            self.foreign_since = None;
            return;
        }
        let since = *self.foreign_since.get_or_insert_with(|| {
            println!("фокус у чужого окна: {}", launcher::foreground_desc());
            Instant::now()
        });
        if since.elapsed() >= Duration::from_millis(FOREIGN_MS) {
            println!(
                "окно игры свёрнуто: фокус у чужой программы ({})",
                launcher::foreground_desc()
            );
            self.held = false;
            self.foreign_since = None;
            self.minimize(w);
        }
    }

    #[cfg(windows)]
    fn hold_mouse(&self, w: &Window, (left, top, right, bottom): (u32, u32, u32, u32)) {
        use windows::Win32::{
            Foundation::RECT,
            UI::WindowsAndMessaging::{ClipCursor, GetClipCursor},
        };
        if !self.focused || self.target.is_none() || !self.full() || !w.has_focus() {
            return;
        }
        let Ok(at) = w.inner_position() else { return };
        let want = RECT {
            left: at.x + left as i32,
            top: at.y + top as i32,
            right: at.x + right as i32,
            bottom: at.y + bottom as i32,
        };
        let mut now = RECT::default();
        // SAFETY: обе функции получают только свои локальные прямоугольники.
        unsafe {
            if GetClipCursor(&mut now).is_ok() && now != want {
                let _ = ClipCursor(Some(&want));
            }
        }
    }

    /// Планетарный бой просит экран — отдать целиком: из полного экрана выйти, окно свернуть; кончился — вернуть окно (оно
    /// свернулось и само, уступив бою фокус; режим ставит [`Display::focus`], когда фокус придёт).
    fn lend(&mut self, w: &Window) {
        if battle_screen::back() && self.target.is_some() {
            w.set_minimized(false);
            w.focus_window();
        }
        let want = battle_screen::wanted();
        if want == self.lent {
            return;
        }
        self.lent = want;
        if want {
            if self.target.is_some() {
                battle_screen::allow_front();
                self.focused = false;
                self.held = false;
                self.minimize(w);
            }
            battle_screen::freed();
        }
    }

    pub fn restore(&self, w: &Window) {
        if self.target.is_some() {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_fullscreen(None);
        }
    }
}

fn period(millihertz: u32, limit: bool) -> Duration {
    if !limit {
        return Duration::ZERO;
    }
    let hz = ((millihertz + 500) / 1000).max(1);
    Duration::from_millis(u64::from(1000 / hz + 1))
}
