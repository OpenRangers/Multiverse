//! Давно не показанные картинки — сжатыми: у каждой текстуры есть копия пикселей в оперативной
//! памяти, и за час игры их набиралось больше гигабайта. Сверх [`KEEP`] копии, которых не было на экране дольше [`IDLE`],
//! сжимает фоновый поток; понадобилась снова — разворачивается сразу, номер текстуры прежний.

use super::{Gfx, Tex};
use std::io::{Read, Write};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Столько несжатых картинок держим без сжатия, байт.
const KEEP: u64 = 512 * 1024 * 1024;
const IDLE: Duration = Duration::from_secs(60);
/// Мельче сжимать незачем.
const MIN: usize = 64 * 1024;
/// За один шаг — не больше стольких байт: шагов два в секунду, поток успевает.
const BATCH: u64 = 32 * 1024 * 1024;
const EVERY: Duration = Duration::from_millis(500);
/// Куски сжимаются отдельно: большой лист разворачивают несколько потоков.
const CHUNK: usize = 1024 * 1024;

type Packed = Vec<Vec<u8>>;
type Job = (Arc<Vec<u8>>, mpsc::Sender<Packed>);

/// Где копия картинки.
#[derive(Default)]
pub(super) enum Cold {
    /// Как есть, в `Tex::pixels`.
    #[default]
    No,
    /// Сжимается; `Tex::pixels` ещё цел.
    Busy(mpsc::Receiver<Packed>),
    /// Сжата, `Tex::pixels` пуст.
    Packed(Packed),
}

/// Поток сжатия и время следующего шага.
#[derive(Default)]
pub(super) struct Cooler {
    tx: Option<mpsc::Sender<Job>>,
    at: Option<Instant>,
}

fn squeeze(px: &[u8]) -> Packed {
    px.chunks(CHUNK)
        .map(|c| {
            let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            let _ = e.write_all(c);
            e.finish().unwrap_or_default()
        })
        .collect()
}

fn unsqueeze(p: &Packed, len: usize) -> Vec<u8> {
    let mut out = vec![0; len];
    let mut jobs: Vec<_> = out.chunks_mut(CHUNK).zip(p).collect();
    let run = |part: &mut [(&mut [u8], &Vec<u8>)]| {
        for (to, from) in part {
            let _ = flate2::read::DeflateDecoder::new(&from[..]).read_exact(to);
        }
    };
    if jobs.len() < 3 {
        run(&mut jobs);
    } else {
        let per = jobs.len().div_ceil(4);
        std::thread::scope(|s| {
            for part in jobs.chunks_mut(per) {
                s.spawn(move || run(part));
            }
        });
    }
    out
}

impl Tex {
    /// Пиксели нужны сейчас.
    pub(super) fn wake(&mut self) {
        if let Cold::Packed(p) = std::mem::take(&mut self.cold) {
            self.pixels = Arc::new(unsqueeze(&p, (self.w * self.h * 4) as usize));
        }
    }
}

impl Gfx {
    /// Картинки кадра показаны сейчас.
    pub(super) fn mark(&mut self, draws: &[super::Draw]) {
        let now = Instant::now();
        for d in draws {
            if let Some(Some(t)) = self.texes.get_mut(d.tex) {
                t.used = now;
            }
        }
    }

    /// Шаг раз в [`EVERY`]: забрать сжатое и отдать потоку давно не показанное.
    pub(super) fn cool(&mut self) {
        let now = Instant::now();
        if self.cooler.at.is_some_and(|t| now < t) {
            return;
        }
        self.cooler.at = Some(now + EVERY);
        self.cool_step(now, KEEP);
    }

    fn cool_step(&mut self, now: Instant, keep: u64) {
        let (mut raw, mut busy) = (0, 0);
        for t in self.texes.iter_mut().flatten() {
            if let Cold::Busy(rx) = &t.cold {
                match rx.try_recv() {
                    Ok(p) => {
                        t.pixels = Arc::default();
                        t.cold = Cold::Packed(p);
                    }
                    Err(mpsc::TryRecvError::Empty) => busy += t.pixels.len() as u64,
                    Err(mpsc::TryRecvError::Disconnected) => t.cold = Cold::No,
                }
            }
            if matches!(t.cold, Cold::No) {
                raw += t.pixels.len() as u64;
            }
        }
        if raw <= keep || busy >= BATCH {
            return;
        }
        let mut old: Vec<(Instant, usize)> = (self.texes.iter().enumerate())
            .filter_map(|(i, t)| Some((i, t.as_ref()?)))
            .filter(|(_, t)| {
                matches!(t.cold, Cold::No)
                    && t.pixels.len() >= MIN
                    && now.saturating_duration_since(t.used) >= IDLE
            })
            .map(|(i, t)| (t.used, i))
            .collect();
        old.sort_unstable();
        for (_, i) in old {
            if raw <= keep || busy >= BATCH {
                break;
            }
            let Some(t) = self.texes[i].as_mut() else {
                continue;
            };
            let (tx, rx) = mpsc::channel();
            let work = self.cooler.tx.get_or_insert_with(|| {
                let (work, jobs) = mpsc::channel::<Job>();
                std::thread::spawn(move || {
                    while let Ok((px, done)) = jobs.recv() {
                        let _ = done.send(squeeze(&px));
                    }
                });
                work
            });
            if work.send((t.pixels.clone(), tx)).is_err() {
                self.cooler.tx = None;
                break;
            }
            let n = t.pixels.len() as u64;
            t.cold = Cold::Busy(rx);
            raw -= n;
            busy += n;
        }
    }
}
