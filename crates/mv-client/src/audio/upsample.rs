//! Повышение частоты WAV перед микшером. У линейной интерполяции rodio
//! верхняя полоса эффектов 22050 Гц тише до 6 дБ.
//! Считаем только текущий кадр, без задержки на обработку длинного звука.
use rodio::Source;
use std::sync::OnceLock;
use std::time::Duration;

const HALF: usize = 16;
const N: usize = HALF * 2;
const PHASES: usize = 512;
type Taps = [f32; N];

fn coefficients() -> &'static [Taps] {
    static TABLE: OnceLock<Vec<Taps>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=PHASES)
            .map(|phase| {
                // Интерполяция Ланцоша. Нормировка сохраняет постоянный уровень.
                let sinc = |x: f64| if x == 0.0 { 1.0 } else { x.sin() / x };
                let mut taps: Taps = std::array::from_fn(|i| {
                    let x = (i + 1) as f64 - HALF as f64 - phase as f64 / PHASES as f64;
                    let t = std::f64::consts::PI * x;
                    (sinc(t) * sinc(t / HALF as f64)) as f32
                });
                let sum: f32 = taps.iter().sum();
                taps.iter_mut().for_each(|v| *v /= sum);
                taps
            })
            .collect()
    })
}

pub(super) fn effect(bytes: Vec<u8>, rate: u32) -> Option<Box<dyn Source<Item = f32> + Send>> {
    let wav = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE");
    let src = rodio::Decoder::new(std::io::Cursor::new(bytes))
        .ok()?
        .convert_samples::<f32>();
    if wav
        && (1..=2).contains(&src.channels())
        && (8000..=24000).contains(&src.sample_rate())
        && rate > src.sample_rate()
    {
        Some(Box::new(Up::new(src, rate)))
    } else {
        Some(Box::new(src))
    }
}

struct Up<S> {
    src: S,
    rate: u32,
    kernel: &'static [Taps],
    window: [Taps; 2],
    channel: usize,
    // Дробная часть позиции в исходных кадрах, знаменатель — rate.
    phase: u64,
    // Число действительных кадров справа, включая текущий.
    left: usize,
}

impl<S: Source<Item = f32>> Up<S> {
    fn new(src: S, rate: u32) -> Self {
        let mut s = Self {
            src,
            rate,
            kernel: coefficients(),
            window: [[0.0; N]; 2],
            channel: 0,
            phase: 0,
            left: 0,
        };
        // Слева HALF − 1 нулей, затем первый кадр и HALF следующих.
        for _ in 0..=HALF {
            s.read_frame();
        }
        s
    }

    fn read_frame(&mut self) {
        let first = self.src.next();
        self.left += usize::from(first.is_some());
        for (i, buf) in self.window[..self.src.channels() as usize]
            .iter_mut()
            .enumerate()
        {
            buf.copy_within(1.., 0);
            buf[N - 1] = if i == 0 { first } else { self.src.next() }.unwrap_or_default();
        }
    }
}

impl<S: Source<Item = f32>> Iterator for Up<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.left == 0 {
            return None;
        }
        let denom = u64::from(self.rate);
        let phase = ((self.phase * PHASES as u64 + denom / 2) / denom) as usize;
        let sample = self.window[self.channel]
            .iter()
            .zip(&self.kernel[phase])
            .map(|(a, b)| a * b)
            .sum();
        self.channel += 1;
        if self.channel == self.src.channels() as usize {
            self.channel = 0;
            self.phase += u64::from(self.src.sample_rate());
            if self.phase >= denom {
                self.phase -= denom;
                self.left -= 1;
                self.read_frame();
            }
        }
        Some(sample)
    }
}

impl<S: Source<Item = f32>> Source for Up<S> {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.src.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        self.src.total_duration()
    }
}
