//! Звук: музыка и звуки из пакетов игры, в своём потоке.
//!
//! Музыка — OGG в файлах `.dat` под `music/` по категориям блока `Music` в `Main.dat`: меню — `Base`, место игрока — `Nation.<раса>`, `StarMap`… (выбирает игра, [`Audio::menu`]).
//! Смена категории — затухание прежней дорожки, 200 мс тишины, нарастание новой. Звуки — WAV
//! под `Sound/`. Дорожка затухает сама, не доиграв последние 5…7 с ([`own_fade`]), затем — следующая случайная из той же
//! категории.
//!
//! Разовые звуки и звуки групп — прямо в микшер (`play_raw` с усилением), не через `rodio::Sink`: запись устройства
//! вывода показала, что `Sink` портит начало короткого звука — щелчки и наведение кнопок звучали иначе.

mod music;
mod output;
mod pick;
mod upsample;

use mv_core::Rng;
use mv_data::Vfs;
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Множители громкости из настроек, тысячные: музыка, звуки. Поверх громкости запуска
/// (`--music`, `--sfx`); звучащая музыка подстраивается в своём потоке.
static MUSIC_PM: AtomicU32 = AtomicU32::new(1000);
static SFX_PM: AtomicU32 = AtomicU32::new(1000);
/// «Звуки» и «Музыка» вкл/выкл — как при запуске.
static ON_AT_START: AtomicU32 = AtomicU32::new(3);

/// Окно игры неактивно: звук глушится, но идёт дальше; [`AWAY_FULL`] — игра в полном экране.
static AWAY: AtomicU32 = AtomicU32::new(0);
const AWAY_FULL: u32 = 2;

fn away(on: bool, full: bool) -> u32 {
    match (on, full) {
        (true, _) => 0,
        (false, false) => 1,
        (false, true) => AWAY_FULL,
    }
}

/// Окно игры стало активным или нет; `full` — полный экран (`Window=False`).
pub fn active(on: bool, full: bool) {
    let state = away(on, full);
    if AWAY.swap(state, Ordering::Relaxed) != state {
        eprintln!(
            "звук: окно {}, t {}",
            if on {
                "активно"
            } else {
                "неактивно — тишина"
            },
            unix_ms()
        );
    }
}

/// Настройки звука: `start` — при запуске (вкл/выкл запоминаются), иначе — после «Применить» (только громкость).
pub fn settings(l: &crate::screens::settings::Live, start: bool) {
    if start {
        ON_AT_START.store(
            u32::from(l.sound) | (u32::from(l.music) << 1),
            Ordering::Relaxed,
        );
    }
    let on = ON_AT_START.load(Ordering::Relaxed);
    let pm = |on: bool, v: i32| if on { (v.clamp(0, 100) * 10) as u32 } else { 0 };
    let sfx = if on & 1 != 0 {
        sfx_gain(l.sound_volume)
    } else {
        0.0
    };
    SFX_PM.store((sfx * 1000.0).round() as u32, Ordering::Relaxed);
    MUSIC_PM.store(pm(on & 2 != 0, l.music_volume), Ordering::Relaxed);
}

fn music_gain(slider: f32, phase: f32) -> f32 {
    if slider <= 0.0 {
        0.0
    } else {
        db_gain(slider * phase)
    }
}

pub(crate) fn db_gain(level: f32) -> f32 {
    10f32.powf(1.5 * (level.clamp(0.0, 1.0) - 1.0))
}

pub fn sfx_gain(v: i32) -> f32 {
    let v = v.clamp(0, 100);
    if v == 0 {
        return 0.0;
    }
    db_gain(v as f32 / 100.0)
}

fn factor(a: &AtomicU32) -> f32 {
    a.load(Ordering::Relaxed) as f32 / 1000.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    /// Категория музыки (список — [`Audio::menu`]): меню, место игрока, бой, гибель.
    Menu,
    /// Тишина (заставки при запуске без своей музыки).
    Silent,
}

enum Msg {
    Mood(Mood),
    /// Затихнуть, если нет заслонки скрипта (экран загрузки).
    Hush,
    /// Экран загрузки сейва закрылся: дорожка категории места на 3 с.
    Loaded(Vec<(u32, String)>),
    /// Категория на одну дорожку (бой в плёнке суток), потом — снова категория места.
    Once(Vec<(u32, String)>),
    /// Музыка события текстового квеста: звучащая дорожка гаснет всегда, затем одна дорожка категории.
    Event(Vec<(u32, String)>),
    /// Категория места без смены дорожки: выбор — когда звучащая кончится.
    Next(Vec<(u32, String)>),
    /// Запасная категория `All`: выбор совпал с последней запущенной дорожкой.
    All(Vec<(u32, String)>),
    /// Петля группы фона космоса: файл и громкость 0…1; `None` — выключить.
    Loop {
        group: u32,
        path: Option<String>,
        vol: f32,
    },
    /// Звук группы: одна копия на группу — пока звучит прежний, новый не играет.
    Group {
        group: u32,
        path: String,
    },
    Sfx(String),
    StopSimple,
    /// `StartMusic`: категория или ровно этот файл (`exact`) — без замены на `All`.
    Start {
        list: Vec<(u32, String)>,
        exact: bool,
    },
    Override(Option<Vec<(u32, String)>>),
    StopFile,
    Current(mpsc::Sender<String>),
    Menu(Vec<(u32, String)>),
    Track(Option<String>),
}

/// Выбор по весам: первая запись, на которой накопленный вес превысит `x` (`x < сумма весов`).
pub fn weighted(list: &[(u32, String)], x: u32) -> usize {
    let mut acc = 0u32;
    for (i, (w, _)) in list.iter().enumerate() {
        acc += w;
        if acc > x {
            return i;
        }
    }
    list.len().saturating_sub(1)
}

/// Копия шлёт в тот же поток звука (бой аркады партии поверх игры).
#[derive(Clone)]
pub struct Audio {
    tx: Option<mpsc::Sender<Msg>>,
    // Заслонка принадлежит клиенту, даже если у него нет устройства вывода.
    playlist: Arc<std::sync::Mutex<String>>,
}

/// Затухание и нарастание музыки: громкость ±0,1 каждые 100 мс; между дорожками — 200 мс тишины.
const FADE_TICK: Duration = Duration::from_millis(100);
// Погрешность пробуждения не копим. После долгой остановки не проигрываем
// пачку просроченных шагов за один кадр.
fn next_tick(deadline: Instant, now: Instant) -> Instant {
    if now.duration_since(deadline) >= FADE_TICK {
        now + FADE_TICK
    } else {
        deadline + FADE_TICK
    }
}

/// Громкость петли фона; на время планетарного боя — тишина.
fn loop_volume(quiet: bool, sfx: f32, vol: f32) -> f32 {
    if quiet {
        0.0
    } else {
        sfx * factor(&SFX_PM) * vol
    }
}

/// Музыка, пока идёт планетарный бой: в начале — затухание, потом
/// ничего, что бы ни просили экраны и скрипты. Категорию места они меняют: с неё музыка и вернётся.
fn battle_step(was_quiet: bool) -> pick::Step {
    if was_quiet {
        pick::Step::Keep
    } else {
        pick::Step::Fade(None)
    }
}

fn unix_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// Новый вид экрана квеста `q` после показанного `last` (прохождение и шаг, `None` — экрана не было): открыт ли экран
/// заново и есть ли шаг, который ещё не звучал. Новое прохождение без закрытия — тоже открытие, и шаги у него считаются с начала.
pub fn quest_step(last: Option<(u32, u32)>, q: &mv_proto::QuestScreen) -> (bool, bool) {
    let last = last.filter(|l| l.0 == q.run);
    (last.is_none(), last.map_or(0, |l| l.1) != q.cue)
}

/// Отдельная звуковая дорожка ролика. Её конец задаёт сам ролик.
fn play(vfs: &Vfs, sink: &rodio::Sink, path: &str) {
    if let Ok(bytes) = vfs.read(path)
        && let Ok(src) = rodio::Decoder::new(Cursor::new(bytes))
    {
        sink.append(src);
        sink.play();
    }
}

const CHUNK_S: u64 = 2;
const AHEAD_S: u64 = 6;
const TAIL_BYTES: usize = 51_200;

fn own_fade(ogg: &[u8]) -> Option<Duration> {
    let id = ogg.windows(7).take(128).position(|w| w == b"\x01vorbis")?;
    let rate = u64::from(u32::from_le_bytes(
        ogg.get(id + 12..id + 16)?.try_into().ok()?,
    ));
    // Страницы: отсчётов до конца страницы и её конец в файле.
    let mut pages: Vec<(u64, usize)> = Vec::new();
    let mut at = 0usize;
    while let Some(h) = ogg.get(at..at + 27).filter(|h| h.starts_with(b"OggS")) {
        let segs = usize::from(h[26]);
        let body: usize = (ogg.get(at + 27..at + 27 + segs)?.iter())
            .map(|&b| usize::from(b))
            .sum();
        let granule = i64::from_le_bytes(h[6..14].try_into().ok()?);
        at += 27 + segs + body;
        // −1 — на странице не кончился ни один пакет.
        if let Ok(g) = u64::try_from(granule) {
            pages.push((g, at));
        }
    }
    let total = pages.last()?.0;
    if rate == 0 {
        return None;
    }
    (1..=total / rate / CHUNK_S)
        .map(|n| n * CHUNK_S)
        .find(|t| {
            let need = (t + AHEAD_S) * rate;
            let taken = pages.iter().find(|p| p.0 >= need).map_or(at, |p| p.1);
            at - taken <= TAIL_BYTES
        })
        .map(|t| Duration::from_secs(t + CHUNK_S))
}

impl Audio {
    /// Без звука.
    pub fn off() -> Self {
        Self {
            tx: None,
            playlist: Default::default(),
        }
    }

    pub fn start(vfs: Vfs, music: f32, sfx: f32, seed: u32) -> Self {
        let (tx, rx) = mpsc::channel::<Msg>();
        std::thread::spawn(move || {
            let out = output::Output::start();
            let music_sink = out.sink();
            let mut rng = Rng::new(seed);
            // Категория места, заслонка скрипта, запасная `All` и правила выбора.
            let mut choice = pick::Choice::default();
            // Последняя запущенная дорожка: помнится и после конца.
            let mut current: Option<String> = None;
            // Дорожка поверх обстановки: без затухания, играет один раз, пока не снята.
            let mut track: Option<String> = None;
            let mut fixed: Option<String> = None;
            // Каждая смена поколения останавливает все простые звуки, но не петли и не группы.
            // Разовые эффекты поступают в свой поток строго по очереди.
            // Чтение звука не задерживает смену трека и затухание.
            let (effects, requests) =
                mpsc::channel::<(String, Arc<std::sync::atomic::AtomicBool>, f32)>();
            {
                let vfs = vfs.clone();
                let out = out.clone();
                std::thread::spawn(move || {
                    for (path, active, v) in requests {
                        if !active.load(Ordering::Relaxed) {
                            continue;
                        }
                        // Прямой вывод без Sink сохраняет начало коротких звуков.
                        if let Ok(bytes) = vfs.read(&path)
                            && let Some(src) = upsample::effect(bytes, out.rate())
                            && out.play(src.amplify(v).stoppable().periodic_access(
                                Duration::from_millis(5),
                                move |s| {
                                    if !active.load(Ordering::Relaxed) {
                                        s.stop();
                                    }
                                },
                            ))
                        {
                            eprintln!("звук: {path} громкость {v:.2}, t {}", unix_ms());
                        } else {
                            eprintln!("звук: не играет {path}");
                        }
                    }
                });
            }
            let mut simple = Arc::new(std::sync::atomic::AtomicBool::new(true));
            let mut queue = music::Queue::default();
            let mut deadline = Instant::now() + FADE_TICK;
            // Идёт планетарный бой со своим звуком: игра молчит.
            let mut quiet = false;
            // Петли (файл, проигрыватель, громкость) и звуки групп фона космоса по номеру группы.
            let mut loops: std::collections::BTreeMap<u32, (String, rodio::Sink, f32)> =
                std::collections::BTreeMap::new();
            // Звучащие звуки групп: счётчик гаснет до нуля, когда звук кончился; оборванные вместе с устройством — не гаснут.
            let mut groups: std::collections::BTreeMap<u32, Arc<AtomicUsize>> =
                std::collections::BTreeMap::new();
            let mut lost = out.lost();
            // Громкость звуков, с которой звучат петли.
            let mut heard = SFX_PM.load(Ordering::Relaxed);
            use rodio::Source;
            loop {
                let mut wait = deadline.saturating_duration_since(Instant::now());
                if queue.switching() {
                    wait = wait.min(Duration::from_millis(10));
                }
                let mut step = pick::Step::Keep;
                let msg = rx.recv_timeout(wait);
                if lost != out.lost() {
                    lost = out.lost();
                    groups.clear();
                }
                let was_quiet = std::mem::replace(&mut quiet, crate::battle_screen::running());
                if quiet != was_quiet {
                    eprintln!(
                        "звук: {}, t {}",
                        if quiet {
                            "планетарный бой — игра молчит"
                        } else {
                            "планетарный бой кончился"
                        },
                        unix_ms()
                    );
                    if quiet {
                        simple.store(false, Ordering::Relaxed);
                        simple = Arc::new(std::sync::atomic::AtomicBool::new(true));
                    }
                }
                // Источник стоит, и новой громкости петле никто не пришлёт — а настройку сменили.
                let volume = SFX_PM.load(Ordering::Relaxed);
                if quiet != was_quiet || std::mem::replace(&mut heard, volume) != volume {
                    for (_, s, vol) in loops.values() {
                        s.set_volume(loop_volume(quiet, sfx, *vol));
                    }
                }
                let brief = queue.brief().map(String::from);
                let now = pick::Now {
                    last: brief.as_deref().or(current.as_deref()),
                    sounds: brief.is_some() || queue.playing() && !music_sink.empty(),
                };
                match msg {
                    Ok(Msg::Mood(m)) => step = choice.mood(m, now, &mut rng),
                    Ok(Msg::Hush) => step = choice.hush(),
                    Ok(Msg::Menu(l)) => step = choice.place(l, now, &mut rng),
                    Ok(Msg::Loaded(l)) => step = choice.loaded(l, now, &mut rng),
                    Ok(Msg::Once(_)) if queue.scripted() => {}
                    Ok(Msg::Once(l)) => step = choice.once(&l, now, &mut rng),
                    Ok(Msg::Event(l)) => step = choice.event(&l, now, &mut rng),
                    Ok(Msg::Next(l)) => choice.list = l,
                    Ok(Msg::All(l)) => choice.all = l,
                    Ok(Msg::Loop { group, path, vol }) => {
                        let same =
                            path.is_some() && loops.get(&group).map(|(p, ..)| p) == path.as_ref();
                        if !same && let Some((_, s, _)) = loops.remove(&group) {
                            s.stop();
                            eprintln!("звук: петля {group} выкл");
                        }
                        if !same
                            && let Some(p) = path
                            && let Ok(bytes) = vfs.read(&p)
                            && let Some(src) = upsample::effect(bytes, out.rate())
                        {
                            use rodio::Source;
                            let s = out.sink();
                            s.append(src.repeat_infinite());
                            eprintln!("звук: петля {group} {p}, t {}", unix_ms());
                            loops.insert(group, (p, s, vol));
                        }
                        if let Some((_, s, v)) = loops.get_mut(&group) {
                            *v = vol;
                            s.set_volume(loop_volume(quiet, sfx, vol));
                        }
                    }
                    Ok(Msg::Group { .. } | Msg::Sfx(_)) if quiet => {}
                    Ok(Msg::Group { group, path }) => {
                        let busy = groups
                            .get(&group)
                            .is_some_and(|c| c.load(Ordering::Relaxed) > 0);
                        if !busy
                            && let Ok(bytes) = vfs.read(&path)
                            && let Some(src) = upsample::effect(bytes, out.rate())
                        {
                            let c = Arc::new(AtomicUsize::new(1));
                            let v = sfx * factor(&SFX_PM);
                            let src = rodio::source::Done::new(src.amplify(v), c.clone());
                            if out.play(src) {
                                eprintln!("звук: группа {group} {path}, t {}", unix_ms());
                                groups.insert(group, c);
                            }
                        }
                    }
                    Ok(Msg::Track(t)) => track = t,
                    Ok(Msg::Start { list, exact }) => {
                        track = None;
                        step = pick::Step::Cut(choice.script(&list, exact, now, &mut rng));
                    }
                    Ok(Msg::Override(l)) => step = choice.set_lock(l, now, &mut rng),
                    Ok(Msg::StopFile) => step = pick::Step::Fade(None),
                    Ok(Msg::Current(reply)) => {
                        let file = if music_sink.empty() {
                            None
                        } else {
                            fixed.as_ref().or(current.as_ref())
                        };
                        let _ = reply.send(file.cloned().unwrap_or_default());
                    }
                    Ok(Msg::StopSimple) => {
                        simple.store(false, Ordering::Relaxed);
                        simple = Arc::new(std::sync::atomic::AtomicBool::new(true));
                    }
                    Ok(Msg::Sfx(path)) => {
                        let _ = effects.send((path, simple.clone(), sfx * factor(&SFX_PM)));
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                // Громкость музыки из настроек — сразу.
                let volume = factor(&MUSIC_PM);
                if let Some(t) = track.clone() {
                    if fixed.as_ref() != Some(&t) {
                        music_sink.stop();
                        eprintln!("звук: дорожка {t}, t {}", unix_ms());
                        play(&vfs, &music_sink, &t);
                        fixed = Some(t);
                        queue = music::Queue::default();
                    }
                    music_sink.set_volume(music * music_gain(volume, 1.0));
                    deadline = Instant::now() + FADE_TICK;
                    continue;
                }
                let now = Instant::now();
                let tick = now >= deadline;
                if tick {
                    deadline = next_tick(deadline, now);
                }
                let unfixed = fixed.take().is_some();
                if unfixed {
                    music_sink.stop();
                }
                if quiet {
                    step = battle_step(was_quiet);
                }
                // Музыки нет и ничего не ждёт — выбор музыки места.
                // В полном экране неактивная игра новой дорожки не выбирает.
                let held = AWAY.load(Ordering::Relaxed) == AWAY_FULL;
                if !quiet && !held && step == pick::Step::Keep && !queue.busy() && (tick || unfixed)
                {
                    let silence = pick::Now {
                        last: current.as_deref(),
                        sounds: false,
                    };
                    step = choice.idle(silence, &mut rng);
                }
                match step {
                    pick::Step::Keep => {}
                    pick::Step::Fade(next) => queue.change(&vfs, next, now, false),
                    // `StartMusic`: «стоп сразу», потом дорожка скрипта.
                    pick::Step::Cut(next) => queue.change(&vfs, next, now, true),
                    pick::Step::Brief(next) => queue.change_brief(&vfs, next, now),
                }
                let vol = queue.poll(&music_sink, &mut current, now);
                music_sink.set_volume(music * music_gain(volume, vol));
            }
        });
        Self {
            tx: Some(tx),
            playlist: Default::default(),
        }
    }

    pub fn stop_simple(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::StopSimple);
        }
    }

    /// Скрипт спрашивает проигрыватель клиента. Управление не меняет ГПСЧ мира.
    pub fn script_music(
        &self,
        func: &str,
        args: &[String],
        category: impl Fn(&str) -> Vec<(u32, String)>,
    ) -> String {
        let Some(cmd) = args.first() else {
            return String::new();
        };
        let msg = match (func, cmd.as_str()) {
            ("StartMusic", path) if path.contains('.') => Msg::Start {
                list: vec![(1, mv_data::cfg::to_vfs_path(path))],
                exact: true,
            },
            ("StartMusic", cat) => Msg::Start {
                list: category(cat),
                exact: false,
            },
            ("MusicControls", "SetPlayListOverride") => {
                let Some(k) = args.get(1) else {
                    return String::new();
                };
                self.playlist.lock().unwrap().clone_from(k);
                Msg::Override((!k.is_empty()).then(|| category(k)))
            }
            ("MusicControls", "GetPlayListOverride") => {
                return self.playlist.lock().unwrap().clone();
            }
            ("MusicControls", "GetCurFile") => {
                let (tx, rx) = mpsc::channel();
                if let Some(audio) = &self.tx
                    && audio.send(Msg::Current(tx)).is_ok()
                {
                    return rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
                }
                return String::new();
            }
            ("MusicControls", "StopCurFile") => Msg::StopFile,
            _ => return String::new(),
        };
        if let Some(tx) = &self.tx {
            let _ = tx.send(msg);
        }
        String::new()
    }

    pub fn mood(&self, m: Mood) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Mood(m));
        }
    }

    /// «Затихнуть» без заслонки скрипта: экран загрузки. С заслонкой дорожка звучит дальше.
    pub fn hush(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Hush);
        }
    }

    /// Экран загрузки сейва закрылся: дорожка из `list` — на 3 с, потом выбирает экран.
    pub fn loaded(&self, list: Vec<(u32, String)>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Loaded(list));
        }
    }

    /// Звучащая дорожка затухает, следующую в первом кадре тишины выбирает экран — из категории места.
    pub fn stop_file(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::StopFile);
        }
    }

    /// Явный выбор музыки экрана, в том числе при неизменном списке.
    pub fn menu(&self, list: Vec<(u32, String)>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Menu(list));
        }
    }

    /// Категория на одну дорожку: звучащая в неё входит — доигрывает; иначе
    /// затухание и дорожка из `list`; кончилась — снова категория места.
    pub fn once(&self, list: Vec<(u32, String)>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Once(list));
        }
    }

    /// Музыка события текстового квеста: затухание, одна дорожка из `list`, потом — категория места.
    pub fn event(&self, list: Vec<(u32, String)>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Event(list));
        }
    }

    /// Экран открылся, но музыку не выбирает (закрылся текстовый квест, вернулись из настроек…): звучащая дорожка
    /// доигрывает, следующая — из категории места `list`; музыки нет — сразу. `None` — у экрана музыки нет: после звучащей тишина.
    pub fn after_quest(&self, list: Option<Vec<(u32, String)>>) {
        if let Some(tx) = &self.tx {
            let play = list.is_some();
            let _ = tx.send(Msg::Next(list.unwrap_or_default()));
            if play {
                let _ = tx.send(Msg::Mood(Mood::Menu));
            }
        }
    }

    /// Квест из меню закрылся в список, у которого своей музыки нет: исход квеста — дорожка
    /// доигрывает, выход через вопрос (`left`) — затихает; дальше тишина.
    pub fn menu_quest_closed(&self, left: bool) {
        if left {
            self.hush();
        }
        self.after_quest(None);
    }

    /// Петля группы фона космоса: файл в пакетах и громкость 0…1; `None` — выключить.
    pub fn loop_set(&self, group: u32, path: Option<String>, vol: f32) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Loop { group, path, vol });
        }
    }

    /// Звук группы (случайные звуки космоса): пока звучит прежний той же группы, новый не играет.
    pub fn group_play(&self, group: u32, path: &str) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Group {
                group,
                path: path.to_string(),
            });
        }
    }

    /// Запасная категория `All`.
    pub fn all(&self, list: Vec<(u32, String)>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::All(list));
        }
    }

    /// Дорожка поверх обстановки (`None` — снять: снова музыка обстановки).
    pub fn track(&self, path: Option<String>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Track(path));
        }
    }

    /// Звук по пути в пакетах (выстрел, взрыв).
    pub fn play(&self, path: &str) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Sfx(path.to_string()));
        }
    }
}
