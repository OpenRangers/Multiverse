//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// Ландшафты (`Lands`), их пресеты генератора (`LandPresets`) и названия (`LandNames`).
pub const LANDS: [&str; 10] = [
    "",
    "continent",
    "islands",
    "winter",
    "temperate",
    "tropical",
    "desert",
    "cold",
    "mars",
    "variety",
];
const LAND_PRESETS: [&str; 10] = [
    "",
    "continent",
    "islands",
    "winter",
    "biome_temperate",
    "biome_tropical",
    "biome_desert",
    "biome_cold",
    "biome_mars",
    "variety",
];
pub const LAND_NAMES: [&str; 10] = [
    "Случайный (континент, острова, зима)",
    "Континент",
    "Острова",
    "Зима",
    "Умеренный пояс",
    "Тропики",
    "Пустыня",
    "Холод",
    "Марс",
    "Разные ландшафты",
];
const CLASSIC: [&str; 3] = ["continent", "islands", "winter"];
const CLASSIC_TITLES: [&str; 3] = ["Континент", "Острова", "Зима"];
pub const CENTERS: [&str; 3] = ["", "base", "armed"];
pub const CENTER_NAMES: [&str; 3] = ["Нет", "Пустая — кто первый захватит", "С турелями — форт"];
pub const SIZES: [&str; 4] = ["", "l", "m", "s"];
pub const SIZE_NAMES: [&str; 4] = [
    "Как задумано ландшафтом",
    "Большая 290×290",
    "Средняя 230×230",
    "Малая 180×180",
];
const SIZE_CELLS: [i32; 4] = [0, 290, 230, 180];
pub const FACS: [&str; 3] = ["", "mid", "few"];
pub const FAC_NAMES: [&str; 3] = ["Как задумано ландшафтом", "Поменьше — 6", "Мало — 3"];
const FAC_COUNTS: [i32; 3] = [0, 6, 3];
pub const KEEP_NAMES: [&str; 2] = ["Новая карта", "Та же карта"];
pub const BASES: [&str; 7] = ["", "3", "4", "5", "6", "7", "8"];
pub const BASES_NAMES: [&str; 7] = ["2 — дуэль", "3", "4", "5", "6", "7", "8"];
pub const SEED_MAX: i32 = 999_999_999;

/// Стадии генератора (`GenStages`) и их названия (`GenStageNames`).
pub const STAGES: [&str; 12] = [
    "queue",
    "start",
    "layout",
    "skeleton",
    "terrain",
    "materials",
    "objects",
    "nav",
    "routes",
    "dressing",
    "write",
    "done",
];
const STAGE_NAMES: [&str; 12] = [
    "в очереди",
    "запуск",
    "раскладка",
    "каркас",
    "рельеф",
    "грунт",
    "постройки",
    "проходимость",
    "маршруты",
    "отделка",
    "запись",
    "готово",
];

/// Генератор не ответил за столько — снят (`WaitForExit(360000)`).
const GEN_TIMEOUT: Duration = Duration::from_secs(360);

fn idx(list: &[&str], v: &str) -> usize {
    list.iter().position(|x| *x == v).unwrap_or(0)
}

/// Настройки генерации комнаты.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GenOpts {
    pub land: String,
    pub center: String,
    pub size: String,
    pub fac: String,
    pub bases: String,
    /// После боя — та же карта.
    pub keep: bool,
    /// Номер карты (0 — новый для каждой карты).
    pub seed: i32,
}

impl GenOpts {
    /// Новой комнаты (`GenOpts.Room`, как `LobbyRoom.GenSet` сервера): после боя та же карта.
    pub fn room() -> Self {
        Self {
            keep: true,
            ..Self::default()
        }
    }

    /// Клеток на сторону, сколько хочет генератор под столько баз (`CellsFor`).
    pub fn cells_for(bases: i32) -> i32 {
        match bases {
            ..=2 => 70,
            3 => 100,
            b => 110 + 25 * (b - 4).max(0),
        }
    }

    pub fn base_count(&self) -> i32 {
        self.bases.parse().unwrap_or(2)
    }

    pub fn land_index(&self) -> usize {
        idx(&LANDS, &self.land)
    }
    pub fn center_index(&self) -> usize {
        idx(&CENTERS, &self.center)
    }
    pub fn size_index(&self) -> usize {
        idx(&SIZES, &self.size)
    }
    pub fn fac_index(&self) -> usize {
        idx(&FACS, &self.fac)
    }
    pub fn bases_index(&self) -> usize {
        idx(&BASES, &self.bases)
    }
    pub fn cells(&self) -> i32 {
        SIZE_CELLS[self.size_index()]
    }

    /// Кольцо из семи-восьми баз не влезает в малую карту: размер на ступень больше (окно настроек лаунчера, `OK`).
    pub fn fit_size(&mut self) {
        while self.size_index() > 0 && self.cells() < Self::cells_for(self.base_count()) {
            self.size = SIZES[self.size_index() - 1].to_string();
        }
    }

    /// `genset=land,center,size,fac,keep,seed[,bases]` из `STATE` (`FromWire`); чужое слово — `None`.
    pub fn from_wire(w: &str) -> Option<Self> {
        let f: Vec<&str> = w.split(',').collect();
        if f.len() < 6 {
            return None;
        }
        let g = Self {
            land: f[0].into(),
            center: f[1].into(),
            size: f[2].into(),
            fac: f[3].into(),
            keep: f[4] == "1",
            bases: f.get(6).copied().unwrap_or("").into(),
            seed: if !f[5].is_empty() && f[5].len() <= 9 {
                f[5].parse().ok().filter(|&s| s > 0).unwrap_or(0)
            } else {
                0
            },
        };
        (LANDS.contains(&g.land.as_str())
            && CENTERS.contains(&g.center.as_str())
            && SIZES.contains(&g.size.as_str())
            && FACS.contains(&g.fac.as_str())
            && BASES.contains(&g.bases.as_str()))
        .then_some(g)
    }

    /// Слова для `STATE` (`Wire`).
    pub fn wire(&self) -> String {
        let mut s = format!(
            "{},{},{},{},{},{}",
            self.land,
            self.center,
            self.size,
            self.fac,
            u8::from(self.keep),
            if self.seed > 0 {
                self.seed.to_string()
            } else {
                String::new()
            }
        );
        if !self.bases.is_empty() {
            s.push(',');
            s.push_str(&self.bases);
        }
        s
    }

    /// Поля для `GENSET|…` (`Line`).
    pub fn line(&self) -> String {
        self.wire().replace(',', "|")
    }

    fn classic(seed: i32) -> usize {
        (seed.unsigned_abs() % CLASSIC.len() as u32) as usize
    }

    /// Пресет генератора (`Preset`).
    pub fn preset(&self, seed: i32) -> String {
        if self.land.is_empty() {
            CLASSIC[Self::classic(seed)].into()
        } else {
            LAND_PRESETS[self.land_index()].into()
        }
    }

    /// Имя файла карты (`FileOf`): с умолчаниями — прежнее `gen_<пресет>_<сид>`.
    pub fn file_of(&self, seed: i32) -> String {
        let land = if self.land.is_empty() {
            CLASSIC[Self::classic(seed)].to_string()
        } else {
            self.land.clone()
        };
        let mut tag = if self.center.is_empty() && self.size.is_empty() && self.fac.is_empty() {
            land
        } else {
            format!(
                "{land}x{}{}{}",
                self.center.chars().next().unwrap_or('n'),
                if self.size.is_empty() {
                    "p"
                } else {
                    &self.size
                },
                self.fac.chars().next().unwrap_or('p')
            )
        };
        if !self.bases.is_empty() {
            tag.push('b');
            tag.push_str(&self.bases);
        }
        format!("gen_{tag}_{seed}.cmap")
    }

    /// Название карты (`Title`).
    pub fn title(&self, seed: i32) -> String {
        let land = if self.land.is_empty() {
            CLASSIC_TITLES[Self::classic(seed)]
        } else {
            LAND_NAMES[self.land_index()]
        };
        let mut s = format!("Случайная карта: {land}");
        if !self.bases.is_empty() {
            s.push_str(&format!(", баз {}", self.bases));
        }
        match self.center.as_str() {
            "base" => s.push_str(", пустая база посередине"),
            "armed" => s.push_str(", база с турелями посередине"),
            _ => {}
        }
        if self.size_index() > 0 {
            let c = self.cells();
            s.push_str(&format!(", {c}x{c}"));
        }
        match self.fac.as_str() {
            "mid" => s.push_str(", заводов поменьше"),
            "few" => s.push_str(", заводов мало"),
            _ => {}
        }
        format!("{s} №{seed}")
    }

    /// Ключи генератора (`Args`): серой базе нужно зеркало, четыре базы ставятся без сгиба.
    pub fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        if !self.bases.is_empty() {
            a.extend([
                "--sides".into(),
                self.bases.clone(),
                "--allow-ai-bases".into(),
            ]);
        }
        if !self.center.is_empty() {
            a.extend([
                "--symmetry".into(),
                if self.bases == "4" {
                    "none"
                } else {
                    "mirror_x"
                }
                .into(),
                "--set".into(),
                format!("layout.center_base={}", self.center),
            ]);
        }
        if self.size_index() > 0 {
            let c = self.cells();
            a.extend(["--size".into(), format!("{c}x{c}")]);
        }
        if self.fac_index() > 0 {
            a.extend([
                "--set".into(),
                format!("layout.neutral_factories={}", FAC_COUNTS[self.fac_index()]),
            ]);
        }
        a
    }

    /// Для чата: какой будет следующая карта (`Describe`).
    pub fn describe(&self) -> String {
        let mut s = LAND_NAMES[self.land_index()].to_string();
        if self.bases_index() > 0 {
            s.push_str(&format!("; баз {}", self.bases));
        }
        if self.center_index() > 0 {
            s.push_str(&format!(
                "; база посередине: {}",
                CENTER_NAMES[self.center_index()]
            ));
        }
        if self.size_index() > 0 {
            s.push_str(&format!("; {}", SIZE_NAMES[self.size_index()]));
        }
        if self.fac_index() > 0 {
            s.push_str(&format!("; заводы: {}", FAC_NAMES[self.fac_index()]));
        }
        if self.keep {
            s.push_str("; после боя та же карта");
        }
        if self.seed > 0 {
            s.push_str(&format!("; номер {}", self.seed));
        }
        s
    }
}

/// Ход генерации комнаты (`GENPROG|pct|stage|attempt|try`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub pct: i32,
    pub stage: String,
    pub attempt: i32,
    pub tries: i32,
}

impl Progress {
    /// Этап словами (`GenBarText` без процента).
    pub fn stage_name(&self) -> &'static str {
        STAGES
            .iter()
            .position(|s| *s == self.stage)
            .map_or("запуск", |i| STAGE_NAMES[i])
    }

    /// Текст полосы (`GenBarText`).
    pub fn text(&self) -> String {
        let st = self.stage_name();
        let mut s = format!("Генерация: {st} — {}%", self.pct);
        if self.attempt > 1 {
            s.push_str(&format!(", попытка {}", self.attempt));
        }
        if self.tries > 1 {
            s.push_str(&format!(", карта {}", self.tries));
        }
        s
    }
}

pub fn generator(kit_root: &Path) -> Option<PathBuf> {
    let p = kit_root.join(r"FightsLab\maptools\mapgen.exe");
    p.is_file().then_some(p)
}

/// Весть генератора: ход (`PROGRESS <pct> <stage> <attempt>`) или конец (`Err` — причина словами).
#[derive(Debug, PartialEq, Eq)]
pub enum GenEv {
    Progress(Progress),
    Done(Result<(), String>),
}

/// Строка хода генератора (`LocalGenProgress`): `PROGRESS <pct> <stage> <attempt>`, стадия — из известных.
pub fn parse_progress(line: &str) -> Option<Progress> {
    let f: Vec<&str> = line.split(' ').collect();
    if f.len() < 4 || f[0] != "PROGRESS" || !STAGES.contains(&f[2]) {
        return None;
    }
    Some(Progress {
        pct: f[1].parse::<i32>().ok()?.clamp(0, 100),
        stage: f[2].into(),
        attempt: f[3].parse().ok()?,
        tries: 1,
    })
}

/// Генерация в своём потоке (`StartLocalGen`): ход и итог — в `rx`.
pub struct GenJob {
    pub rx: Receiver<GenEv>,
    pub file: String,
    pub title: String,
    pub out: PathBuf,
}

/// Запустить генератор: карта `opts` номер `seed` ложится в `Matrix\Map` комплекта под именем [`GenOpts::file_of`].
pub fn start(exe: &Path, kit_root: &Path, opts: &GenOpts, seed: i32) -> GenJob {
    let file = opts.file_of(seed);
    let out = kit_root.join("Matrix").join("Map").join(&file);
    let mut args: Vec<String> = vec![
        "--game".into(),
        kit_root.display().to_string(),
        "--preset".into(),
        opts.preset(seed),
        "--seed".into(),
        seed.to_string(),
    ];
    args.extend(opts.args());
    args.extend([
        "--out".into(),
        out.display().to_string(),
        "--quiet".into(),
        "--json".into(),
        "--progress".into(),
    ]);
    let (tx, rx) = channel();
    let (exe, out2) = (exe.to_path_buf(), out.clone());
    std::thread::spawn(move || {
        let r = run(&exe, &args, &out2, &tx);
        let _ = tx.send(GenEv::Done(r));
    });
    GenJob {
        rx,
        file,
        title: opts.title(seed),
        out,
    }
}

fn run(
    exe: &Path,
    args: &[String],
    out: &Path,
    tx: &std::sync::mpsc::Sender<GenEv>,
) -> Result<(), String> {
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Без окна консоли (`CreateNoWindow`).
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    // Оба потока — по мере прихода: чтение одного до конца при полном другом остановило бы оба процесса.
    let stdout = child.stdout.take();
    let tx2 = tx.clone();
    let reader = std::thread::spawn(move || {
        if let Some(s) = stdout {
            for l in BufReader::new(s).lines().map_while(Result::ok) {
                if let Some(p) = parse_progress(&l) {
                    let _ = tx2.send(GenEv::Progress(p));
                }
            }
        }
    });
    let stderr = child.stderr.take();
    let errs = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let t0 = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if t0.elapsed() > GEN_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("генератор не ответил за 6 минут".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = reader.join();
    let err = errs.join().unwrap_or_default();
    if !status.success() {
        let last = err.trim().lines().last().unwrap_or("").trim().to_string();
        return Err(format!("код {}: {last}", status.code().unwrap_or(-1)));
    }
    if !out.is_file() {
        return Err("файл не появился".into());
    }
    Ok(())
}
