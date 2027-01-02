use crate::forms::{Form, Kind, Rect, build, draw::push_clipped, res::Res};
use crate::gfx::{Draw, Gfx, OwnTex};

const STEP_MS: u64 = 20;
const STEP: f64 = 0.008;
/// Загрузка сейва: не быстрее 0,5 % за 20 мс — полная полоса не быстрее 4 с.
pub const STEP_LOAD: f64 = 0.005;
/// Загрузка картинок `ML.Load`: не быстрее 5 % за 20 мс.
pub const STEP_PICS: f64 = 0.05;
const PICS_MAX_MS: u64 = 15_000;

/// Стороны шторок: части `PL<сторона>`, их картинки `PL<сторона>Image`, ключи
/// `Bm.FormLoad2.Shutter<сторона><nn>`.
pub const SHUTTER_SIDES: [&str; 4] = ["Left", "Right", "Top", "Bottom"];
/// Таймер шторок — 17 мс, шаг открытости — 0,03.
const SHUT_MS: u64 = 17;
const SHUT_STEP: f64 = 0.03;

/// У панели есть шторки: все четыре части и их картинки.
pub fn has_shutters(f: &Form) -> bool {
    SHUTTER_SIDES
        .iter()
        .all(|s| f.find(&format!("PL{s}")).is_some() && f.find(&format!("PL{s}Image")).is_some())
}

/// Вид фона по группе: без шторок — 0: `I[1, 2]`, 1: `I[3, 6]`, 2: 7, 3: 8; со шторками — 0: `I[1, 7]`,
/// 1: `I[8, 13]`, 2: 14, 3: 15. Тяга генератором интерфейса — у нас по `seed`.
pub fn style_of(group: u32, seed: u32, shutters: bool) -> u32 {
    match (shutters, group) {
        (false, 0) => 1 + seed % 2,
        (false, 1) => 3 + seed % 4,
        (false, 2) => 7,
        (false, _) => 8,
        (true, 0) => 1 + seed % 7,
        (true, 1) => 8 + seed % 6,
        (true, 2) => 14,
        (true, _) => 15,
    }
}

thread_local! {
    /// Вид фона, выбранный последним: группа и зерно [`style_of`]. Он общий для всех экранов загрузки и держится до
    /// нового выбора. Экраны живут в одном потоке — окна.
    static STYLE: std::cell::Cell<Option<(u32, u32)>> = const { std::cell::Cell::new(None) };
}

/// Запомнить вид фона, с которым открывается панель.
pub fn note_style(group: u32, seed: u32) {
    STYLE.set(Some((group, seed)));
}

/// Выбрать вид фона группы заново — случайно.
pub fn choose_style(group: u32) -> (u32, u32) {
    static RNG: std::sync::Mutex<u64> = std::sync::Mutex::new(0);
    let seed = RNG.lock().map_or(0, |mut x| {
        if *x == 0 {
            *x = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64)
                | 1;
        }
        // 84 делится на размеры всех групп: 2, 4, 6 и 7 видов.
        super::form_sound::rand_below(&mut x, 84)
    });
    note_style(group, seed);
    (group, seed)
}

/// Вид фона для экрана загрузки: выбранный последним, а не выбран за запуск — случайный группы 0.
pub fn last_style() -> (u32, u32) {
    STYLE.get().unwrap_or_else(|| choose_style(0))
}

/// Вид фона перелёта вместе со станцией: при включённом видео не меняется, при выключенном —
/// группа 2.
pub fn film_style(video: bool, seed: u32) -> (u32, u32) {
    if !video {
        note_style(2, seed);
    }
    last_style()
}

/// Открытость шторок через `k` шагов таймера: открытие — `0,03·k`, закрытие — `1 − 0,03·k`.
fn shut_f(k: u64, opening: bool) -> f64 {
    let d = SHUT_STEP * k as f64;
    if opening { d } else { 1.0 - d }
}

/// Поставить шторки на открытость `open`: `PLLeft` x = `−Round(W·f·0,34)`, `PLRight` x = `Round(W·f·0,34)`,
/// `PLTop` y = `−Round(H·f·0,61)`, `PLBottom` y = `Round(H·f·0,39)`; вторая координата — своя; при `f ≤ 0` — на 0.
pub fn set_shutters(f: &mut Form, open: f64) {
    let (w, h) = (f64::from(f.size.0), f64::from(f.size.1));
    let o = open.max(0.0);
    let r = |v: f64| v.round_ties_even() as i32;
    let place = [
        ("PLLeft", Some(-r(w * o * 0.34)), None),
        ("PLRight", Some(r(w * o * 0.34)), None),
        ("PLTop", None, Some(-r(h * o * 0.61))),
        ("PLBottom", None, Some(r(h * o * 0.39))),
    ];
    for (name, x, y) in place {
        if let Some(id) = f.find(name) {
            let n = &mut f.nodes[id];
            n.pos.0 = x.unwrap_or(n.pos.0);
            n.pos.1 = y.unwrap_or(n.pos.1);
        }
    }
    f.relayout();
}

/// Ролик перелёта со станцией.
pub struct Film {
    vid: crate::video::Video,
    /// Микросекунд на кадр и кадров всего.
    us: u32,
    frames: u32,
    t0: Option<u64>,
    tex: OwnTex,
    applied: Option<u32>,
    /// Ролик кончился: виден последний кадр, ход перелёта идёт.
    ended: bool,
}

impl Film {
    /// Ролик по ключу `Lang.dat` «файл,категория»: файл от папки установки; итог — ролик и категория музыки.
    pub fn open(value: &str, dir: &std::path::Path) -> Option<(Self, Option<String>)> {
        let mut it = value.split(',').map(str::trim);
        let path = crate::video::film_path(dir, it.next()?)?;
        let cat = it.next().filter(|c| !c.is_empty()).map(str::to_string);
        let (us, frames) = crate::video::avi_timing(&path)?;
        let vid = crate::video::Video::open(&path)?;
        Some((
            Self {
                vid,
                us,
                frames,
                t0: None,
                tex: OwnTex::default(),
                applied: None,
                ended: false,
            },
            cat,
        ))
    }
}

/// Кадр ролика через `ms` от начала при `us` микросекунд на кадр: `Round(0,001 · мс · кадров в секунду)`; `Round`
/// Delphi — половина к чётному.
pub fn film_frame(ms: u64, us: u32) -> u32 {
    (ms as f64 * 1000.0 / f64::from(us.max(1))).round_ties_even() as u32
}

pub struct Jump {
    /// Ролик перелёта со станцией — пока идёт, панели нет.
    pub film: Option<Film>,
    /// Признак «прилёт со станцией»: перелёт со станцией при включённом видео — шторки экрана
    /// станции на прилёте сразу открыты, без анимации, даже если ролик не открылся.
    pub ride: bool,
    /// Смена музыки: `Some(Some(кат))` — категория ролика, `Some(None)` — оборвать (конец ролика).
    cue: Option<Option<String>>,
    /// Шаг прогресса за 20 мс.
    step: f64,
    t0: Option<u64>,
    /// Прогресс к моменту прилёта (с него — вторая половина).
    at_arrival: Option<(u64, f64)>,
    pub progress: f64,
    /// Полоса дошла до 1 после прилёта.
    pub done: bool,
    /// У панели шторки мода, и анимация перехода включена.
    pub shut: bool,
    pub group: u32,
    pub seed: u32,
    /// Шторки едут: начало (часы клиента) и направление (`true` — открываются).
    moving: Option<(u64, bool)>,
    max_left: usize,
    ticks: u64,
    /// С какого часа файл партии уходит на сервер ([`Jump::sending`]).
    sending: Option<u64>,
}

/// Отправка короче — без строки: на обычной связи она мелькнула бы.
const SENDING_MS: u64 = 1_000;

/// То же с шагом `step` за 20 мс.
pub fn progress_by(ms: u64, arrival: Option<(u64, f64)>, step: f64) -> f64 {
    let flying = (ms / STEP_MS) as f64 * step;
    let p = match arrival {
        None => flying.min(0.5),
        Some((ms_arr, p_arr)) => p_arr + (ms.saturating_sub(ms_arr) / STEP_MS) as f64 * step,
    };
    // ML.GameLoad закрывается при 99,9 %, прыжок — выше 99 %.
    let full = if step == STEP_LOAD {
        p >= 0.999
    } else {
        p > 0.99
    };
    if full { 1.0 } else { p }
}

fn bar_images() -> impl Iterator<Item = String> {
    (1..=17).map(|i| format!("PLB{i}"))
}

/// Части полосы не зависят от ещё неизвестного дня вылета. Пока
/// корабль летит к границе, их можно раскодировать в очереди формы.
pub fn prepare_bar(res: &mut Res, size: (i32, i32)) {
    let Some(f) = build::build(&res.cfg, "Jump") else {
        return;
    };
    let shutters = has_shutters(&f) && super::settings::live().anim_change_form;
    let mut request = |name: &str| {
        if let Some(image) = f.find(name).and_then(|id| f.nodes[id].param("Image")) {
            res.preload_key(size, crate::forms::layout::key_of(image));
        }
    };
    if shutters {
        for name in bar_images() {
            request(&name);
        }
    } else {
        for name in ["ShipPanelImage", "LoadAnim", "LoadAnimText"] {
            request(name);
        }
    }
}

/// Собрать экран перелёта с фоном указанной группы.
pub fn open(res: &mut Res, size: (i32, i32), group: u32, seed: u32) -> Option<(Form, Jump)> {
    open_screen(res, size, group, seed, "Jump", STEP)
}

/// Панель загрузки экрана `screen` (`Jump`, `GameLoad`, `Load`) во весь экран: вид фона — группа `group` по `seed`
/// ([`style_of`]), шаг прогресса `step` за 20 мс. Шторки мода — закрыты; их картинки и картинки полосы грузятся сразу
/// ([`Res::load_sync`]): панель видна с первого кадра.
pub fn open_screen(
    res: &mut Res,
    size: (i32, i32),
    group: u32,
    seed: u32,
    screen: &str,
    step: f64,
) -> Option<(Form, Jump)> {
    let mut f = build::build(&res.cfg, screen)?;
    f.layout(size.0, size.1, &|k| res.frame(k));
    // У `ML.Load` — ещё чёрный фон и картинка заставки: заставок здесь нет.
    for n in ["IntroRect", "Intro", "Film"] {
        f.set_active(n, false);
    }
    f.set_active("PLBar", false);
    let parts = has_shutters(&f);
    let shut = parts && super::settings::live().anim_change_form;
    let style = style_of(group, seed, shut);
    if shut {
        // При открытии шторки взяты из формы назначения (Planet, StarMap…).
        // В её ML остались исходные размеры макета, а сама картинка полноэкранная.
        for n in ["PanelLoad".to_string()]
            .into_iter()
            .chain(
                SHUTTER_SIDES
                    .iter()
                    .flat_map(|s| [format!("PL{s}"), format!("PL{s}Image")]),
            )
            .chain(bar_images())
        {
            if let Some(id) = f.find(&n) {
                f.nodes[id].size = size;
            }
        }
        for s in SHUTTER_SIDES {
            if let Some(id) = f.find(&format!("PL{s}Image")) {
                let n = &mut f.nodes[id];
                n.p.insert(
                    "Image".into(),
                    format!("GI,Bm.FormLoad2.Shutter{s}{style:02}"),
                );
                n.p.insert("MvCover".into(), "1".into());
            }
        }
        // Части полосы мода — картинки во весь экран (`Bm.FormLoad2.ShutterLoadbar<i>`), та же вырезка.
        for i in 1..=17 {
            if let Some(id) = f.find(&format!("PLB{i}")) {
                f.nodes[id].p.insert("MvCover".into(), "1".into());
            }
        }
        let names = SHUTTER_SIDES
            .iter()
            .map(|s| format!("PL{s}Image"))
            .chain(bar_images());
        for n in names {
            let key = f
                .find(&n)
                .and_then(|id| f.nodes[id].param("Image"))
                .map(|v| crate::forms::layout::key_of(v).to_string());
            if let Some(k) = key {
                res.load_sync(&crate::forms::draw::screen_key(f.size, &k));
            }
        }
        set_shutters(&mut f, 0.0);
    } else {
        // Анимация перехода выключена — как без шторок: частей мода не видно.
        if parts {
            for s in SHUTTER_SIDES {
                f.set_active(&format!("PL{s}"), false);
            }
        }
        if let Some(id) = f.find("BGImage") {
            f.nodes[id]
                .p
                .insert("Image".into(), format!("GI,Bm.FormLoad2.Style{style}"));
        }
        // В отличие от картинок самой игры, фон выбран только сейчас. Если
        // поставить его в общую очередь, первые кадры покажут пустую рамку.
        for name in ["BGImage", "ShipPanelImage", "LoadAnim", "LoadAnimText"] {
            if let Some(image) = f.find(name).and_then(|id| f.nodes[id].param("Image")) {
                res.load_sync(crate::forms::layout::key_of(image));
            }
        }
    }
    f.set_active("PanelLoad", true);
    f.relayout();
    Some((
        f,
        Jump {
            film: None,
            ride: false,
            cue: None,
            step,
            t0: None,
            at_arrival: None,
            progress: 0.0,
            done: false,
            shut,
            group,
            seed,
            moving: None,
            max_left: 0,
            ticks: 0,
            sending: None,
        },
    ))
}

impl Jump {
    /// Поставить ролик перед ходом перелёта: панель скрыта, музыка — категория ролика.
    pub fn with_film(&mut self, f: &mut Form, film: Film, cat: Option<String>) {
        self.film = Some(film);
        self.cue = Some(cat);
        f.set_active("PanelLoad", false);
        f.relayout();
    }

    /// Ролик ещё идёт (ход перелёта не начат).
    pub fn film_playing(&self) -> bool {
        self.film.as_ref().is_some_and(|f| !f.ended)
    }

    /// Смена музыки, если была.
    pub fn take_cue(&mut self) -> Option<Option<String>> {
        self.cue.take()
    }

    /// Кадр ролика на весь экран (пока он идёт).
    pub fn draw_film(&mut self, gfx: &mut Gfx, size: (i32, i32), now: u64) -> Vec<Draw> {
        let Some(film) = self.film.as_mut() else {
            return vec![];
        };
        let t0 = *film.t0.get_or_insert(now);
        let last = film.frames.saturating_sub(1);
        let k = if film.ended {
            last
        } else {
            film_frame(now.saturating_sub(t0), film.us).min(last)
        };
        if film.applied != Some(k)
            && let Some((index, im)) = film.vid.take_frame(k)
        {
            film.tex.0 = Some(gfx.video_frame(film.tex.0, im));
            film.applied = Some(index);
        }
        let mut out = Vec::new();
        if let Some(t) = film.tex.0 {
            let full = Rect::new(0, 0, size.0, size.1);
            let (w, h) = gfx.tex_size(t);
            let dst = super::script_video::cover(size, (w as i32, h as i32));
            push_clipped(&mut out, t, dst, [0.0, 0.0, 1.0, 1.0], &full, 1.0);
        }
        out
    }

    /// Кадр: `flying` — игрок ещё в гиперпространстве (у станции — станция ещё летит). Пока идёт ролик, ход перелёта
    /// не начинается; конец ролика (номер кадра ≥ числа кадров) — музыка обрывается, отсчёт хода — с этого кадра, а
    /// панель так и остаётся скрытой.
    pub fn tick(&mut self, f: &mut Form, res: &mut Res, now: u64, flying: bool) {
        if self.step == STEP_LOAD && self.t0.is_none() {
            self.show(f, res);
            return;
        }
        self.tick_loaded(f, res, now, flying, None);
    }

    pub fn tick_loaded(
        &mut self,
        f: &mut Form,
        res: &mut Res,
        now: u64,
        flying: bool,
        space_load: Option<(usize, usize)>,
    ) {
        if let Some(film) = self.film.as_mut()
            && !film.ended
        {
            let t0 = film.t0.unwrap_or(now);
            if film_frame(now.saturating_sub(t0), film.us) < film.frames {
                return;
            }
            film.ended = true;
            self.cue = Some(None);
        }
        let t0 = *self.t0.get_or_insert(now);
        let ms = now.saturating_sub(t0);
        let tick = ms / STEP_MS;
        let mut steps = tick.saturating_sub(self.ticks);
        self.ticks = tick;
        if !flying && self.at_arrival.is_none() {
            self.at_arrival = Some((ms, self.progress));
            steps = 0;
        }
        self.progress = match space_load {
            Some((total, left)) if !flying => {
                arrival_progress(self.progress, steps, self.step, total, left)
            }
            _ => progress_by(ms, self.at_arrival, self.step),
        };
        self.done = self.at_arrival.is_some() && self.progress >= 1.0;
        self.show(f, res);
    }

    /// Кадр панели взлёта `ML.Load`: `left` — сколько картинок вида системы ещё грузится. Доля
    /// `готово / всего` = `1 − left / наибольшее left` (нет ждущих — 1); показанный прогресс растёт к ней не быстрее
    /// шага за 20 мс и не убывает; при 100 % панель снята. Значит, не меньше 20 шагов (0,4 с), а пока картинки грузятся —
    /// дольше. Не дольше [`PICS_MAX_MS`].
    pub fn tick_pics(&mut self, f: &mut Form, res: &mut Res, now: u64, left: usize) {
        let t0 = *self.t0.get_or_insert(now);
        let ms = now.saturating_sub(t0);
        self.max_left = self.max_left.max(left);
        let target = if left == 0 || ms >= PICS_MAX_MS {
            1.0
        } else {
            1.0 - left as f64 / self.max_left as f64
        };
        let k = ms / STEP_MS;
        let steps = k.saturating_sub(self.ticks);
        self.ticks = k;
        let p = self
            .progress
            .max(target.min(self.progress + steps as f64 * self.step));
        self.progress = p.min(1.0);
        self.done = self.progress >= 1.0;
        self.show(f, res);
    }

    /// Загрузка кончилась сразу: прогресс 1, панель снимается без своего кадра.
    pub fn finish(&mut self, f: &mut Form, res: &mut Res) {
        self.progress = 1.0;
        self.done = true;
        self.show(f, res);
    }

    /// До отправки первого кадра на экран GameLoad показывает ноль. Время
    /// ожидания картинок и удержания предыдущего экрана в полосу не входит.
    pub(super) fn save_presented(&mut self, now: u64) {
        self.t0.get_or_insert(now);
    }

    /// Прогресс на панели: проценты, кадр анимации, части полосы.
    fn show(&mut self, f: &mut Form, res: &mut Res) {
        let p = self.progress;
        f.set_text(
            "PLProgress",
            // `round(100·p + 0,5)`; `Round` Delphi — половина к чётному: 0,5 → 50 %.
            &format!("{}%", (100.0 * p + 0.5).round_ties_even() as i32),
        );
        // Кадр анимации — `round((c − 1)·p·2 + 3) mod (c − 1)`.
        let c = f
            .find("LoadAnim")
            .and_then(|id| {
                let key = f.nodes[id].param("Image")?.to_string();
                let key = crate::forms::layout::key_of(&key).to_string();
                res.pic(&key)?.sheet.as_ref().map(|s| s.n)
            })
            .unwrap_or(2)
            .max(2);
        let k = ((f64::from(c - 1) * p * 2.0 + 3.0).round() as u32) % (c - 1);
        if let Some(id) = f.find("LoadAnim") {
            f.nodes[id].p.insert("MvFrame".into(), k.to_string());
        }
        let on = (17.0 * p).round_ties_even() as i32;
        for i in 1..=17 {
            if let Some(id) = f.find(&format!("PLB{i}")) {
                f.nodes[id].active = i <= on;
            }
        }
        f.relayout();
    }

    /// Файл партии уходит на сервер (`percent` — сколько уже ушло): строка над «ЗАГРУЗКА», если отправка дольше
    /// [`SENDING_MS`]. Без неё на медленной связи экран стоял на 50 % минутами и казался зависшим.
    pub fn sending(&mut self, f: &mut Form, now: u64, percent: Option<u32>) {
        const NAME: &str = "MvSending";
        let since = percent.map(|_| *self.sending.get_or_insert(now));
        let line = match (percent, since) {
            (Some(p), Some(t)) if now.saturating_sub(t) >= SENDING_MS => {
                format!("Отправка сохранения на сервер: {p}%")
            }
            _ => String::new(),
        };
        if f.find(NAME).is_none() {
            let Some(at) = f.find("PanelLoad").filter(|_| !line.is_empty()) else {
                return;
            };
            let (w, h) = f.size;
            let r = match f.find("LoadAnim").filter(|_| !self.shut) {
                // Тёмный обод панели над кругом: 12 точек выше картинки.
                Some(id) => {
                    let n = &f.nodes[id];
                    Rect::new(n.pos.0, n.pos.1 - 12, n.size.0, 17)
                }
                // Шторки мода (картинки 16:9 по центру, с обрезкой): под балкой с полосой и словом «загрузка».
                None => {
                    let cover = h.max(w * 9 / 16);
                    Rect::new(0, h / 2 + cover * 7 / 30, w, 17)
                }
            };
            let id = f.add_child(at, Kind::Label, r, -5.0);
            f.nodes[id].name = NAME.into();
            for (k, v) in [
                ("Font", "Font.2Normal"),
                ("TextColor", "255,255,255"),
                ("TextShadow", "1"),
                ("TextShadowColor", "0,0,0"),
                ("AlignX", "Center"),
                ("AlignY", "Center"),
            ] {
                f.nodes[id].p.insert(k.into(), v.into());
            }
        }
        f.set_text(NAME, &line);
        f.relayout();
    }

    /// Начать движение шторок: `opening` — открытие с `f = 0`, иначе закрытие с `f = 1` (полоса — 0).
    pub fn shutters_start(&mut self, f: &mut Form, now: u64, opening: bool) {
        self.moving = Some((now, opening));
        if !opening {
            self.progress = 0.0;
            for i in 1..=17 {
                if let Some(id) = f.find(&format!("PLB{i}")) {
                    f.nodes[id].active = false;
                }
            }
        }
        set_shutters(f, if opening { 0.0 } else { 1.0 });
    }

    /// Закрытие вместо идущего открытия (игрок взлетел, пока шторки ещё ехали): с той открытости `open`, до которой дошли.
    pub fn shutters_close_from(&mut self, f: &mut Form, now: u64, open: f64) {
        self.shutters_start(f, now, false);
        let done = ((1.0 - open.clamp(0.0, 1.0)) / SHUT_STEP).round() as u64;
        self.moving = Some((now.saturating_sub(done * SHUT_MS), false));
        set_shutters(f, open.clamp(0.0, 1.0));
    }

    /// Открытость открывающихся шторок сейчас; не открываются — `None`.
    pub fn shutters_open(&self, now: u64) -> Option<f64> {
        let (t0, opening) = self.moving?;
        opening.then(|| shut_f(now.saturating_sub(t0) / SHUT_MS, true).min(1.0))
    }

    /// Шаг шторок; `true` — доехали: открытие — `f ≥ 1` (панель снимается), закрытие — `f ≤ −0,025` (шторки на 0).
    pub fn shutters_tick(&mut self, f: &mut Form, now: u64) -> bool {
        let Some((t0, opening)) = self.moving else {
            return true;
        };
        let v = shut_f(now.saturating_sub(t0) / SHUT_MS, opening);
        let over = if opening { v >= 1.0 } else { v <= -0.025 };
        set_shutters(
            f,
            if over {
                f64::from(u8::from(opening))
            } else {
                v
            },
        );
        if over {
            self.moving = None;
        }
        over
    }

    /// Шторки едут: `Some(true)` — открываются, `Some(false)` — закрываются.
    pub fn shutters_dir(&self) -> Option<bool> {
        self.moving.map(|m| m.1)
    }
}

fn arrival_progress(previous: f64, steps: u64, step: f64, total: usize, left: usize) -> f64 {
    let limit = if left == 0 {
        1.0
    } else {
        0.5 + 0.5 * total.saturating_sub(left) as f64 / total.max(1) as f64
    };
    let progress = (previous + steps as f64 * step).min(limit);
    if left == 0 && progress > 0.99 {
        1.0
    } else {
        progress
    }
}
