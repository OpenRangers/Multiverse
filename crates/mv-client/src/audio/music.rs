//! Очередь фоновой музыки. Проигрыватель один, декодирование
//! следующей дорожки не блокирует команды и затухание текущей.
use mv_data::Vfs;
use rodio::{Sink, Source};
use std::io::Cursor;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

struct Stream {
    samples: rodio::source::Buffered<rodio::Decoder<Cursor<Vec<u8>>>>,
    fade: Option<Duration>,
}

const CHUNK_MS: u64 = 2000;
const FADE: Duration = Duration::from_secs(1);
const PAUSE: Duration = Duration::from_millis(200);
const SIGNAL: Duration = Duration::from_millis(10);

fn boundary(start: Instant, now: Instant) -> Instant {
    let ns = now.saturating_duration_since(start).as_nanos();
    let chunk = Duration::from_millis(CHUNK_MS).as_nanos();
    start + Duration::from_millis(ns.div_ceil(chunk) as u64 * CHUNK_MS)
}

fn phase(start: Instant, stop: Option<Instant>, now: Instant) -> f32 {
    let steps = |at| (now.saturating_duration_since(at).as_millis() / 100).min(10) as f32;
    let up = steps(start);
    let down = stop.map_or(0., steps);
    (up - down).max(0.) * 0.1
}

struct Pending {
    path: String,
    /// После загрузки сейва: гаснет с первой границы куска, просьба затихнуть уже была.
    brief: bool,
    source: Receiver<Option<Stream>>,
    ready: Option<(Instant, Stream)>,
}

fn decode(vfs: &Vfs, path: &str) -> Option<Stream> {
    let bytes = vfs.read(path).ok()?;
    let fade = super::own_fade(&bytes);
    let music = rodio::Decoder::new(Cursor::new(bytes)).ok()?;
    let samples = 6 * music.sample_rate() as usize * music.channels() as usize;
    // Копия указателя читает вперёд, общий буфер остаётся с первого отсчёта.
    let src = music.buffered();
    src.clone().take(samples).for_each(drop);
    Some(Stream { samples: src, fade })
}

#[derive(Default)]
pub(super) struct Queue {
    playing: Option<Instant>,
    tail: Option<Duration>,
    fade_at: Option<Instant>,
    cut_at: Option<Instant>,
    scripted: bool,
    next: Option<Pending>,
    signal: Option<Instant>,
}

impl Queue {
    // Срок от декодера относится к позиции воспроизведения, а не к моменту
    // заказа файла. Назначенную ранее смену нельзя откладывать до конца файла.
    fn check_tail(&mut self, position: Duration, now: Instant) {
        if self.tail.is_some_and(|end| position >= end) {
            self.tail = None;
            self.fade_at = Some(self.fade_at.map_or(now, |at| at.min(now)));
        }
    }

    pub fn busy(&self) -> bool {
        self.playing.is_some() || self.next.is_some()
    }

    /// Дорожка звучит (и затухая — до самой остановки).
    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }

    pub fn switching(&self) -> bool {
        self.fade_at.is_some() || self.cut_at.is_some() || self.next.is_some()
    }

    /// Ждёт дорожка загрузки: игра уже считает её текущей и последней запущенной.
    pub fn brief(&self) -> Option<&str> {
        (self.next.as_ref())
            .filter(|p| p.brief)
            .map(|p| p.path.as_str())
    }

    /// На экране системы бой не заменяет особую музыку скрипта.
    pub fn scripted(&self) -> bool {
        self.scripted && self.busy()
    }

    // Обычная смена задаёт начало затухания, StartMusic — конец
    // воспроизведения. Уже начавшееся затухание может закончиться раньше.
    fn request_stop(&mut self, now: Instant, cut: bool) {
        if let Some(start) = self.playing {
            let when = if cut {
                &mut self.cut_at
            } else {
                &mut self.fade_at
            };
            when.get_or_insert_with(|| boundary(start, now));
        }
    }

    fn finished(&self, now: Instant) -> bool {
        self.cut_at.is_some_and(|t| now >= t) || self.fade_at.is_some_and(|t| now >= t + FADE)
    }

    /// При StopCurFile дорожка ещё не выбирается. При смене места последний
    /// запрос заменяет ожидающий, но не переносит срок остановки.
    pub fn change(&mut self, vfs: &Vfs, path: Option<String>, now: Instant, scripted: bool) {
        self.request_stop(now, scripted);
        if path.is_none() && self.brief().is_some() {
            return;
        }
        self.scripted = scripted && path.is_some();
        self.next = path.map(|path| {
            let (tx, source) = mpsc::sync_channel(1);
            let data = vfs.clone();
            let file = path.clone();
            std::thread::spawn(move || {
                let _ = tx.send(decode(&data, &file));
            });
            Pending {
                path,
                brief: false,
                source,
                ready: None,
            }
        });
    }

    /// Дорожка загрузки: около 3 с — 1 с нарастания, 1 с на полной громкости, 1 с затухания.
    pub fn change_brief(&mut self, vfs: &Vfs, path: String, now: Instant) {
        self.change(vfs, Some(path), now, false);
        if let Some(p) = self.next.as_mut() {
            p.brief = true;
        }
    }

    pub fn poll(&mut self, sink: &Sink, current: &mut Option<String>, now: Instant) -> f32 {
        if let Some(start) = self.playing {
            // До первого обращения звукового потока к новой дорожке rodio отдаёт позицию прежней.
            let played = sink.get_pos().min(now.saturating_duration_since(start));
            self.check_tail(played, now);
            if !sink.empty() && !self.finished(now) {
                return phase(start, self.fade_at, now);
            }
            sink.stop();
            self.playing = None;
            self.tail = None;
            self.fade_at = None;
            self.cut_at = None;
            self.signal = self.next.as_ref().map(|_| now + SIGNAL);
        }
        let Some(p) = self.next.as_mut() else {
            return 0.;
        };
        if p.ready.is_none() {
            match p.source.try_recv() {
                Ok(Some(src)) => {
                    let at = self.signal.take().unwrap_or(now).max(now) + PAUSE;
                    p.ready = Some((at, src));
                }
                Err(TryRecvError::Empty) => return 0.,
                _ => {
                    eprintln!("звук: не играет {}", p.path);
                    self.next = None;
                    return 0.;
                }
            }
        }
        if p.ready.as_ref().is_some_and(|(at, _)| now >= *at) {
            let (_, src) = p.ready.take().unwrap();
            sink.set_volume(0.);
            sink.append(src.samples);
            self.tail = src.fade;
            sink.play();
            eprintln!("звук: музыка {}, t {}", p.path, super::unix_ms());
            *current = Some(std::mem::take(&mut p.path));
            self.playing = Some(now);
            if p.brief {
                self.fade_at = Some(now + Duration::from_millis(CHUNK_MS));
            }
            self.next = None;
        }
        0.
    }
}
