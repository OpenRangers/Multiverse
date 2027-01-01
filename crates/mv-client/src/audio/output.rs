//! Устройство вывода: открытие, слежение и смена.
//!
//! cpal потерю устройства только печатает, а за сменой основного не следит: отключённые наушники глушили игру до нового
//! входа в меню. Здесь поток вывода живёт в своём потоке: берёт ли устройство отсчёты — раз в [`STEP`], то ли оно
//! основное — раз в [`LOOK`]; пропало или сменилось — открывается заново. Проигрыватели (`Sink`: музыка и петли) при этом
//! те же и звучат с того же места: их отсчёты берёт новое устройство ([`Tap`]). Устройства нет — отсчёты уходят впустую
//! ([`Output::pump`]): дорожки идут своим чередом, и ничто не ждёт звука.

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::queue::SourcesQueueOutput;
use rodio::{OutputStream, OutputStreamHandle, Sink, Source, cpal};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

const STEP: Duration = Duration::from_millis(200);
const LOOK: Duration = Duration::from_millis(1500);
/// Столько устройство не берёт отсчётов — его больше нет.
const SILENT: Duration = Duration::from_millis(1500);
/// Открылось, но отсчётов не взяло ни разу — снова не раньше.
const BROKEN: Duration = Duration::from_secs(15);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Отсчёты проигрывателя: общий источник, чтобы новое устройство продолжило с места прежнего.
#[derive(Clone)]
struct Tap {
    src: Arc<Mutex<SourcesQueueOutput<f32>>>,
    /// Проигрывателя больше нет, источник кончился.
    done: Arc<AtomicBool>,
}

impl Iterator for Tap {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let s = lock(&self.src).next();
        if s.is_none() {
            self.done.store(true, Ordering::Relaxed);
        }
        s.map(now_heard)
    }
}

/// Отсчёт, каким его слышно: окно игры неактивно — ноль, а сам источник идёт дальше.
pub(super) fn heard(away: u32, s: f32) -> f32 {
    if away == 0 { s } else { 0.0 }
}

fn now_heard(s: f32) -> f32 {
    heard(super::AWAY.load(Ordering::Relaxed), s)
}

/// Разовый звук с тем же глушением.
struct Muted<S>(S);

impl<S: Source<Item = f32>> Iterator for Muted<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        self.0.next().map(now_heard)
    }
}

impl<S: Source<Item = f32>> Source for Muted<S> {
    fn current_frame_len(&self) -> Option<usize> {
        self.0.current_frame_len()
    }

    fn channels(&self) -> u16 {
        self.0.channels()
    }

    fn sample_rate(&self) -> u32 {
        self.0.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.0.total_duration()
    }
}

impl Source for Tap {
    fn current_frame_len(&self) -> Option<usize> {
        lock(&self.src).current_frame_len()
    }

    fn channels(&self) -> u16 {
        lock(&self.src).channels()
    }

    fn sample_rate(&self) -> u32 {
        lock(&self.src).sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[derive(Default)]
struct State {
    device: Option<(OutputStreamHandle, u32)>,
    sinks: Vec<Tap>,
    /// Сколько раз устройство терялось: звуки, шедшие на нём, оборвались и конца не скажут.
    lost: u64,
}

/// Вывод звука: проигрыватели и разовые звуки — на нынешнее устройство.
#[derive(Clone, Default)]
pub(super) struct Output(Arc<Mutex<State>>);

impl Output {
    /// Открыть устройство (ждёт первой попытки) и следить за ним, пока жив хоть один клон.
    pub fn start() -> Self {
        let out = Self::default();
        let weak = Arc::downgrade(&out.0);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || watch(&weak, tx));
        let _ = rx.recv();
        out
    }

    /// Проигрыватель, который переживёт смену устройства.
    pub fn sink(&self) -> Sink {
        let (sink, src) = Sink::new_idle();
        let tap = Tap {
            src: Arc::new(Mutex::new(src)),
            done: Default::default(),
        };
        let mut s = lock(&self.0);
        s.sinks.retain(|t| !t.done.load(Ordering::Relaxed));
        if let Some((h, _)) = &s.device {
            let _ = h.play_raw(tap.clone());
        }
        s.sinks.push(tap);
        sink
    }

    /// Разовый звук прямо в микшер; `false` — устройства нет.
    pub fn play(&self, src: impl Source<Item = f32> + Send + 'static) -> bool {
        (lock(&self.0).device.as_ref()).is_some_and(|(h, _)| h.play_raw(Muted(src)).is_ok())
    }

    /// Частота нынешнего устройства; нет его — 0.
    pub fn rate(&self) -> u32 {
        lock(&self.0).device.as_ref().map_or(0, |d| d.1)
    }

    /// Сколько раз устройство терялось.
    pub fn lost(&self) -> u64 {
        lock(&self.0).lost
    }

    fn attach(&self, handle: OutputStreamHandle, rate: u32) {
        let mut s = lock(&self.0);
        s.sinks.retain(|t| !t.done.load(Ordering::Relaxed));
        for t in &s.sinks {
            let _ = handle.play_raw(t.clone());
        }
        s.device = Some((handle, rate));
    }

    fn detach(&self) {
        let mut s = lock(&self.0);
        s.device = None;
        s.lost += 1;
    }

    /// Прошло `dt` без устройства: проигрыватели отдают свои отсчёты в никуда.
    fn pump(&self, dt: Duration) {
        let taps = lock(&self.0).sinks.clone();
        for mut t in taps {
            let mut left = dt.min(Duration::from_secs(1)).as_secs_f64();
            while left > 0.0 && t.next().is_some() {
                left -= 1.0 / (f64::from(t.sample_rate().max(1)) * f64::from(t.channels().max(1)));
            }
        }
    }
}

/// Тихий источник, по которому видно, что устройство берёт отсчёты.
struct Beat(Arc<AtomicU64>, u32);

impl Iterator for Beat {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Some(0.0)
    }
}

impl Source for Beat {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        self.1
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// Слежение за [`Beat`].
struct Pulse {
    count: Arc<AtomicU64>,
    seen: u64,
    at: Instant,
}

impl Pulse {
    /// Берёт ли устройство отсчёты: молчало меньше [`SILENT`].
    fn alive(&mut self, now: Instant) -> bool {
        let n = self.count.load(Ordering::Relaxed);
        if n != self.seen {
            (self.seen, self.at) = (n, now);
        }
        now.saturating_duration_since(self.at) < SILENT
    }
}

struct Live {
    _stream: OutputStream,
    /// Основное устройство в миг открытия (открыться могло и другое — запасное).
    default: cpal::Device,
    pulse: Pulse,
}

/// Основное устройство, не вышло — любое другое.
fn open(out: &Output, now: Instant) -> Option<Live> {
    let host = cpal::default_host();
    let default = host.default_output_device()?;
    let others = host.output_devices().ok().into_iter().flatten();
    for d in std::iter::once(default.clone()).chain(others) {
        let Ok(config) = d.default_output_config() else {
            continue;
        };
        let rate = config.sample_rate().0;
        if let Ok((stream, handle)) = OutputStream::try_from_device_config(&d, config) {
            let count = Arc::new(AtomicU64::new(0));
            let _ = handle.play_raw(Beat(count.clone(), rate));
            out.attach(handle, rate);
            return Some(Live {
                _stream: stream,
                default,
                pulse: Pulse {
                    count,
                    seen: 0,
                    at: now,
                },
            });
        }
    }
    None
}

#[cfg(windows)]
fn same(a: &cpal::Device, b: &cpal::Device) -> bool {
    use cpal::platform::DeviceInner;
    let (DeviceInner::Wasapi(a), DeviceInner::Wasapi(b)) = (a.as_inner(), b.as_inner());
    a == b
}

#[cfg(not(windows))]
fn same(a: &cpal::Device, b: &cpal::Device) -> bool {
    a.name().ok() == b.name().ok()
}

fn watch(state: &Weak<Mutex<State>>, first: Sender<()>) {
    let mut first = Some(first);
    let mut live: Option<Live> = None;
    let mut look = Instant::now();
    let mut last = look;
    loop {
        let Some(out) = state.upgrade().map(Output) else {
            return;
        };
        let now = Instant::now();
        let mut gone = None;
        if let Some(l) = live.as_mut() {
            if !l.pulse.alive(now) {
                let again = if l.pulse.seen > 0 { now } else { now + BROKEN };
                gone = Some(("устройство вывода пропало", again));
            } else if now >= look {
                look = now + LOOK;
                let default = cpal::default_host().default_output_device();
                if default.is_some_and(|d| !same(&d, &l.default)) {
                    gone = Some(("основное устройство вывода сменилось", now));
                }
            }
        }
        if let Some((why, again)) = gone {
            eprintln!("звук: {why}, t {}", super::unix_ms());
            out.detach();
            // Прежнее устройство закрывается раньше, чем его отсчёты возьмёт новое.
            live = None;
            look = again;
        }
        if live.is_none() && now >= look {
            look = now + LOOK;
            live = open(&out, now);
            if live.is_some() {
                eprintln!("звук: вывод {} Гц, t {}", out.rate(), super::unix_ms());
            } else if first.is_some() {
                eprintln!("звук: нет устройства вывода");
            }
        }
        if live.is_none() {
            out.pump(now.saturating_duration_since(last));
        }
        last = now;
        if let Some(tx) = first.take() {
            let _ = tx.send(());
        }
        drop(out);
        std::thread::sleep(STEP);
    }
}
