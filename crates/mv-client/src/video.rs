use mv_media::Rgba;
use std::path::{Path, PathBuf};

/// Ролик `file` от папки установки `dir`. Имя приходит от сервера, из сохранения и из данных модов, поэтому годится только
/// путь вниз с расширением видео: на сетевой путь Windows отдала бы чужой машине хеш пароля.
pub fn film_path(dir: &Path, file: &str) -> Option<PathBuf> {
    let parts = mv_proto::mod_path_parts(file.trim())?;
    let (_, ext) = parts.last()?.rsplit_once('.')?;
    let video = ["vdo", "avi", "webm"];
    (video.iter().any(|v| ext.eq_ignore_ascii_case(v)))
        .then(|| parts.iter().fold(dir.to_path_buf(), |d, p| d.join(p)))
}

/// Сколько окно ждёт открытия ролика и его первого кадра. Декодер — чужой: зависнет он — ролик пропускается, а не
/// стоит вся программа.
const START: std::time::Duration = std::time::Duration::from_secs(5);

/// Открытое видео: кадры читаются только вперёд.
pub struct Video {
    frames: std::sync::mpsc::Receiver<Rgba>,
    /// Номер следующего кадра в файле.
    next: u32,
    /// Последний прочитанный кадр.
    last: Option<Rgba>,
    ended: bool,
}

impl Video {
    /// Открыть файл; `None` — не открылось (нет декодера, не тот формат, не Windows).
    pub fn open(path: &Path) -> Option<Self> {
        #[cfg(windows)]
        {
            // COM и декодер живут на одном потоке. Очередь ограничивает
            // упреждение двумя кадрами, чтение возобновляется по такту ролика.
            let (opened, ready) = std::sync::mpsc::sync_channel(1);
            let (tx, frames) = std::sync::mpsc::sync_channel(2);
            let file = path.display().to_string();
            let path = path.to_owned();
            std::thread::Builder::new()
                .name("mv-video".into())
                .spawn(move || {
                    let Some(mut reader) = mf::Reader::open(&path) else {
                        return;
                    };
                    if opened.send(()).is_err() {
                        return;
                    }
                    while let Some(im) = reader.read() {
                        if tx.send(im).is_err() {
                            break;
                        }
                    }
                })
                .ok()?;
            let v = Self::start(&ready, frames, START);
            if v.is_none() {
                eprintln!("ролик {file}: не открылся или первого кадра нет");
            }
            v
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            None
        }
    }

    /// Ролик начинается с готового первого кадра: `ready` — файл открыт. Нет его за `wait` или декодер кончился раньше —
    /// ролика нет, и показанным он не считается.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn start(
        ready: &std::sync::mpsc::Receiver<()>,
        frames: std::sync::mpsc::Receiver<Rgba>,
        wait: std::time::Duration,
    ) -> Option<Self> {
        let until = std::time::Instant::now() + wait;
        ready.recv_timeout(wait).ok()?;
        let left = until.saturating_duration_since(std::time::Instant::now());
        let first = frames.recv_timeout(left).ok()?;
        Some(Self {
            frames,
            next: 1,
            last: Some(first),
            ended: false,
        })
    }

    fn advance(&mut self, k: u32, wait: bool) {
        use std::sync::mpsc::TryRecvError::*;
        while !self.ended && self.next <= k {
            let r = if wait {
                self.frames.recv().map_err(|_| Disconnected)
            } else {
                self.frames.try_recv()
            };
            match r {
                Ok(im) => {
                    self.last = Some(im);
                    self.next += 1;
                }
                Err(Empty) => break,
                Err(Disconnected) => self.ended = true,
            }
        }
    }

    /// Сохраняем на экране предыдущую текстуру, если декодер пока занят.
    pub fn take_frame(&mut self, k: u32) -> Option<(u32, Rgba)> {
        self.advance(k, false);
        self.last.take().map(|im| (self.next - 1, im))
    }
}

/// Темп и длина видео из главного заголовка AVI (`avih`): микросекунд на кадр и кадров всего; `None` — не AVI.
pub fn avi_timing(path: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut head = vec![0u8; 4096];
    let n = std::fs::File::open(path).ok()?.read(&mut head).ok()?;
    avih(&head[..n])
}

/// Разбор заголовка `avih` в начале файла AVI: `dwMicroSecPerFrame` и `dwTotalFrames` (+8 и +24 от метки).
pub fn avih(head: &[u8]) -> Option<(u32, u32)> {
    if head.get(..4) != Some(b"RIFF".as_slice()) {
        return None;
    }
    let i = head.windows(4).position(|w| w == b"avih")?;
    let u = |o: usize| {
        head.get(i + o..i + o + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (us, frames) = (u(8)?, u(24)?);
    (us > 0 && frames > 0).then_some((us, frames))
}

#[cfg(windows)]
mod mf {
    use mv_media::Rgba;
    use std::path::Path;
    use std::sync::OnceLock;
    use windows::Win32::Media::MediaFoundation::{
        IMFAttributes, IMFSourceReader, MF_ACCESSMODE_READ, MF_BYTESTREAM_CONTENT_TYPE,
        MF_FILEFLAGS_NONE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_SOURCE_READER_ALL_STREAMS,
        MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFCreateAttributes, MFCreateFile,
        MFCreateMediaType, MFCreateSourceReaderFromByteStream, MFMediaType_Video, MFSTARTUP_FULL,
        MFStartup, MFVideoFormat_RGB32,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::core::{HSTRING, Interface};

    const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

    /// Media Foundation — один раз на процесс.
    fn startup() -> bool {
        static OK: OnceLock<bool> = OnceLock::new();
        *OK.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL).is_ok() })
    }

    pub struct Reader {
        r: IMFSourceReader,
        w: u32,
        h: u32,
        /// Шаг строки в байтах; меньше 0 — строки снизу вверх.
        stride: i32,
    }

    impl Reader {
        pub fn open(path: &Path) -> Option<Self> {
            unsafe {
                // COM потока: у окна он уже есть (тогда ответ «другой режим» — не ошибка).
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                if !startup() {
                    return None;
                }
                let url = HSTRING::from(path.as_os_str());
                let bs = MFCreateFile(
                    MF_ACCESSMODE_READ,
                    MF_OPENMODE_FAIL_IF_NOT_EXIST,
                    MF_FILEFLAGS_NONE,
                    &url,
                )
                .ok()?;
                // Расширение `.vdo` системе незнакомо — тип содержимого подсказывает обработчик AVI.
                if let Ok(a) = bs.cast::<IMFAttributes>() {
                    let _ = a.SetString(&MF_BYTESTREAM_CONTENT_TYPE, &HSTRING::from("video/avi"));
                }
                let mut attrs: Option<IMFAttributes> = None;
                MFCreateAttributes(&mut attrs, 1).ok()?;
                let attrs = attrs?;
                attrs
                    .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
                    .ok()?;
                let r = MFCreateSourceReaderFromByteStream(&bs, &attrs).ok()?;
                let _ = r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
                r.SetStreamSelection(VIDEO, true).ok()?;
                let mt = MFCreateMediaType().ok()?;
                mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
                mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok()?;
                r.SetCurrentMediaType(VIDEO, None, &mt).ok()?;
                let cur = r.GetCurrentMediaType(VIDEO).ok()?;
                let fs = cur.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
                let (w, h) = ((fs >> 32) as u32, fs as u32);
                if w == 0 || h == 0 {
                    return None;
                }
                let stride = cur
                    .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                    .map(|s| s as i32)
                    .unwrap_or(w as i32 * 4);
                Some(Self { r, w, h, stride })
            }
        }

        /// Следующий кадр; `None` — конец файла или ошибка.
        pub fn read(&mut self) -> Option<Rgba> {
            unsafe {
                loop {
                    let mut flags = 0u32;
                    let mut sample = None;
                    self.r
                        .ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))
                        .ok()?;
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        return None;
                    }
                    // Пустой ответ (разрыв потока) — читать дальше.
                    let Some(sample) = sample else {
                        continue;
                    };
                    let buf = sample.ConvertToContiguousBuffer().ok()?;
                    let mut p: *mut u8 = std::ptr::null_mut();
                    let mut len = 0u32;
                    buf.Lock(&mut p, None, Some(&mut len)).ok()?;
                    let im = self.convert(std::slice::from_raw_parts(p, len as usize));
                    let _ = buf.Unlock();
                    return im;
                }
            }
        }

        /// BGRX строками с шагом `stride` → RGBA сверху вниз, непрозрачный.
        fn convert(&self, data: &[u8]) -> Option<Rgba> {
            let (w, h) = (self.w as usize, self.h as usize);
            let step = self.stride.unsigned_abs() as usize;
            if step < w * 4 || data.len() < step * h {
                return None;
            }
            let mut px = vec![0u8; w * h * 4];
            for y in 0..h {
                let src_row = if self.stride < 0 { h - 1 - y } else { y };
                let src = &data[src_row * step..src_row * step + w * 4];
                let dst = &mut px[y * w * 4..(y + 1) * w * 4];
                for (d, s) in dst
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<4>().0)
                {
                    *d = [s[2], s[1], s[0], 255];
                }
            }
            Some(Rgba {
                w: self.w,
                h: self.h,
                px,
            })
        }
    }
}
