use crate::forms::{build, res::Res};
use crate::matrixnet::{kit, prepare};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetRole {
    /// Хост боя: порт, сколько людей ждать (с собой) и своя сторона.
    Host {
        port: u16,
        players: u32,
        seed: u32,
        side: i32,
    },
    /// Гость: `адрес:порт` хоста и своя сторона.
    Join { addr: String, side: i32 },
    /// Матч комнаты сервера MatrixNet (протокол 141, [`crate::matrixnet::party`]): ключи входа из `START` комнаты
    /// (`-join`, сторона, жетон места, имя) — как есть.
    Room { args: Vec<String> },
}

impl NetRole {
    pub fn args(&self, name: &str) -> Vec<String> {
        if let NetRole::Room { args } = self {
            return args.clone();
        }
        let mut v: Vec<String> = match self {
            NetRole::Host {
                port,
                players,
                seed,
                ..
            } => vec![
                "-host".into(),
                port.to_string(),
                "-players".into(),
                players.to_string(),
                "-shared".into(),
                "-seed".into(),
                seed.to_string(),
            ],
            NetRole::Join { addr, .. } => vec!["-join".into(), addr.clone()],
            NetRole::Room { .. } => Vec::new(),
        };
        let side = match self {
            NetRole::Host { side, .. } | NetRole::Join { side, .. } => *side,
            NetRole::Room { .. } => 1,
        };
        v.extend(["-side".into(), side.to_string()]);
        if !name.trim().is_empty() {
            v.extend(["-name".into(), name.trim().to_string()]);
        }
        v
    }
}

/// Идущий бой.
pub struct Battle {
    child: crate::battle_screen::Process,
    result: PathBuf,
    /// Номер карты блока `RobotsMap` (для отметки) и сложность 1…3.
    pub number: Option<usize>,
    pub dif: i32,
}

/// Итог боя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Код `Run`: 0 закрыто, 1 меню, 2 поражение, 3 победа, 4 сдача; `None` — файла итога нет (бой упал).
    pub code: Option<i32>,
    /// Первое число статистики боя (время).
    pub time: i64,
    /// Статистика: время, построено и убито роботов, построено и убито турелей,
    /// разрушено зданий.
    pub stats: [i32; 6],
}

/// Текст ключа `Lang.dat`: строки `<ключ>:0`, `:1`, … через `<br>` (дерево по ключу без номера отдаёт только первую
/// строку); ключа нет — `None`.
fn lang_lines(res: &Res, key: &str) -> Option<String> {
    let v: Vec<String> = (0..)
        .map_while(|i| build::lang(&res.cfg, &format!("{key}:{i}")))
        .collect();
    if v.is_empty() {
        build::lang(&res.cfg, key)
    } else {
        Some(v.join("<br>"))
    }
}

/// Разметка текста боя: подстановки `<Star>`, `<Planet>`, `<Player>` — жёлтым (255, 240, 100);
/// `<br>` — перевод строки, `<ll>` — перевод строки, пробел и ещё один, `<clr>…<clrEnd>` — тот же цвет; края срезаны;
/// красная строка — 4 пробела в начале и после каждого перевода строки.
fn markup(s: &str, star: &str, planet: &str, player: &str) -> String {
    let hi = |v: &str| format!("<color=255,240,100>{v}</color>");
    let s = s
        .replace("<Star>", &hi(star))
        .replace("<Planet>", &hi(planet))
        .replace("<Player>", &hi(player))
        .replace("<br>", "\n")
        .replace("<ll>", "\n \n")
        .replace("\r\n", "\n")
        .replace("<clr>", "<color=255,240,100>")
        .replace("<clrEnd>", "</color>");
    let s = s.trim_matches([' ', '\t', '\r', '\n']);
    format!("{INDENT}{}", s.replace('\n', &format!("\n{INDENT}")))
}

/// Красная строка текстов боя.
const INDENT: &str = "    ";

/// Текст боя с подстановками: `<Star>`, `<Planet>`, `<Player>` — `FormLoadRobot.P*` цветом (255, 240, 100);
/// метки и красная строка — [`markup`].
fn battle_text(res: &Res, key: &str) -> String {
    let lang = |k: &str| build::lang(&res.cfg, k).unwrap_or_default();
    markup(
        &lang_lines(res, key).unwrap_or_default(),
        &lang("FormLoadRobot.PStar"),
        &lang("FormLoadRobot.PPlanet"),
        &lang("FormLoadRobot.PPlayer"),
    )
}

/// Значение строки задания: `\n` — перевод строки, `\\` — обратная косая черта.
fn task_value(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n")
}

/// Задание боя: карта, место, язык, сложность `20 + Dif`, три текста, файл
/// итога. У карт блока `RobotsMap` тексты — `RobotsStart` / `RobotsWin` / `RobotsLoss`, у «своих» —
/// `FormLoadRobot.StdBegin` / `StdVictory` / `StdDefeat`.
pub fn task(res: &Res, id: Option<&str>, map: &str, dif: i32, lang: &str, result: &Path) -> String {
    let key = |field: &str, std: &str| match id {
        Some(n) => format!("RobotsMap.{n}.{field}"),
        None => format!("FormLoadRobot.{std}"),
    };
    let place = build::lang(&res.cfg, "FormLoadRobot.PPlace").unwrap_or_default();
    let lines = [
        ("map", map.to_string()),
        ("planet", place),
        ("lang", lang.to_string()),
        ("race", "3".to_string()),
        ("difficulty", (20 + dif.clamp(1, 3)).to_string()),
        ("start", battle_text(res, &key("RobotsStart", "StdBegin"))),
        ("win", battle_text(res, &key("RobotsWin", "StdVictory"))),
        ("loss", battle_text(res, &key("RobotsLoss", "StdDefeat"))),
        ("result", result.display().to_string()),
    ];
    let mut out = String::from("# Multiverse: планетарный бой из главного меню\n");
    for (k, v) in lines {
        out.push_str(&format!("{k}={}\n", task_value(&v)));
    }
    out
}

/// Задание боя кампании: карта, место («планета, система звезда» у
/// правительства), значок расы и ключ сложности, тексты по ключам `Lang.dat` (у скрипта — строка как есть) с
/// подстановками сервера.
pub fn campaign_task(res: &Res, s: &mv_proto::RobotStart, lang: &str, result: &Path) -> String {
    let text = |k: &str| {
        let t = lang_lines(res, k).unwrap_or_else(|| k.to_string());
        markup(&t, &s.star, &s.planet, &s.player)
    };
    let place = if s.place_star.is_empty() {
        s.place.clone()
    } else {
        let star = build::lang(&res.cfg, "FormShip.StorageInfo.StarInfo").unwrap_or_default();
        format!("{}, {star} {}", s.place, s.place_star)
    };
    let lines = [
        ("map", s.map_file.clone()),
        ("planet", place),
        ("lang", lang.to_string()),
        ("race", s.race.to_string()),
        ("difficulty", format!("{:02}", s.difficulty)),
        ("start", text(&s.start)),
        ("win", text(&s.win)),
        ("loss", text(&s.loss)),
        ("result", result.display().to_string()),
    ];
    let mut out = format!(
        "# Multiverse: планетарный бой кампании №{} (вход {})\n",
        s.battle, s.entry
    );
    for (k, v) in lines {
        out.push_str(&format!("{k}={}\n", task_value(&v)));
    }
    out
}

/// Итог по файлу (ключи, порядок строк не важен): `code`, `time` и счётчики статистики.
pub fn parse_result(text: &str) -> Outcome {
    let mut code = None;
    let mut time = 0;
    let mut stats = [0i32; 6];
    for l in text.lines() {
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let n = || v.trim().parse::<i64>().unwrap_or(0);
        match k.trim() {
            "code" => code = v.trim().parse().ok(),
            "time" => {
                time = n();
                stats[0] = time as i32;
            }
            "robots_built" => stats[1] = n() as i32,
            "robots_killed" => stats[2] = n() as i32,
            "turrets_built" => stats[3] = n() as i32,
            "turrets_killed" => stats[4] = n() as i32,
            "buildings_killed" => stats[5] = n() as i32,
            _ => {}
        }
    }
    Outcome { code, time, stats }
}

/// Комплекта нет — что сказать игроку.
pub const NO_KIT: &str = "Не найден MatrixNet для планетарных боёв: он лежит в папке MatrixNet рядом с \
                          Multiverse.exe. Если папка на месте, MatrixNet.exe мог убрать антивирус: верните файл из \
                          карантина или переустановите комплект Multiverse.";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Engine {
    exe: PathBuf,
    cwd: PathBuf,
}

/// Найти движок (см. шапку): `MV_MATRIX_EXE` с рабочим каталогом `game`, иначе первый готовый комплект из
/// [`kit::candidates`] (сохранённая папка — первой). Комплект есть, но не готов — его текст (что сделать игроку); свой
/// готовится сам ([`prepare::ready`]), и чужого вместо него не берём: у партии один движок боя.
fn find(saved: &str, game: Option<&Path>) -> Result<Engine, String> {
    if let Some(exe) = std::env::var_os("MV_MATRIX_EXE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        let cwd = game
            .map(Path::to_path_buf)
            .or_else(|| exe.parent().map(Path::to_path_buf))
            .unwrap_or_default();
        return Ok(Engine { exe, cwd });
    }
    let saved = saved.trim();
    let saved = (!saved.is_empty()).then(|| PathBuf::from(saved));
    let mut why = None;
    for root in kit::candidates(saved.as_deref(), game) {
        match prepare::ready(&root, game) {
            Ok(exe) => return Ok(Engine { exe, cwd: root }),
            Err(e) if prepare::running(&root) => return Err(e),
            Err(e) => {
                why.get_or_insert(e);
            }
        }
    }
    Err(why.unwrap_or_else(|| NO_KIT.to_string()))
}

/// Найденный движок (поиск обходит диски — не чаще раза в несколько секунд): ключ — сохранённая папка комплекта и
/// папка игры; найденный держится, пока файл движка на месте, отказ — 5 с (комплект мог приготовиться).
type Found = (String, Option<PathBuf>, Instant, Result<Engine, String>);
static FOUND: Mutex<Option<Found>> = Mutex::new(None);

fn engine(game: Option<&Path>) -> Result<Engine, String> {
    let saved = kit::Settings::load().kit;
    let game = game
        .map(Path::to_path_buf)
        .or_else(super::settings::game_dir);
    let mut g = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((s, gm, at, r)) = g.as_ref()
        && *s == saved
        && *gm == game
        && match r {
            Ok(e) => e.exe.is_file(),
            Err(_) => at.elapsed() < Duration::from_secs(5),
        }
    {
        return r.clone();
    }
    let r = find(&saved, game.as_deref());
    *g = Some((saved, game, Instant::now(), r.clone()));
    r
}

/// Комплект MatrixNet боя — штамп движка и список карт — для комнаты общего боя на сервере MatrixNet (протокол 141):
/// тот же комплект, что найдёт запуск боя.
pub fn kit(game: Option<&Path>) -> Result<kit::Kit, String> {
    let Engine { cwd, .. } = engine(game)?;
    kit::Kit::open(&cwd)
}

/// Модуля боя нет — почему (комплект не найден или не готов): тогда «Я берусь» у правительства серый; `None` — бой запустится.
pub fn unavailable() -> Option<String> {
    engine(None).err()
}

/// Место боя для портрета в составе: имя (как `-name` того клиента), раса и лицо рейнджера.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seat {
    pub name: String,
    pub race: i32,
    pub face: i32,
}

/// Имя файла портрета места `avatar_<имя>_16.png`: в имени не буква и не цифра — `_`, до 63 знаков; пустое имя — нет файла.
pub fn avatar_file(name: &str) -> Option<String> {
    let safe: String = name
        .chars()
        .take(63)
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    (!safe.is_empty()).then(|| format!("avatar_{safe}_16.png"))
}

/// Портрет 16×16: квадрат от верхнего
/// края портрета (лицо — в верхней части), среднее по клетке, непрозрачный.
pub fn avatar_16(im: &mv_media::Rgba) -> Option<image::RgbaImage> {
    let side = im.w.min(im.h);
    if side < 16 || im.px.len() < (im.w * im.h * 4) as usize {
        return None;
    }
    let mut out = image::RgbaImage::new(16, 16);
    for (cx, cy, px) in out.enumerate_pixels_mut() {
        let (x0, x1) = (cx * side / 16, (cx + 1) * side / 16);
        let (y0, y1) = (cy * side / 16, (cy + 1) * side / 16);
        let mut acc = [0u32; 3];
        let mut n = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * im.w + x) * 4) as usize;
                for (a, c) in acc.iter_mut().zip(&im.px[i..i + 3]) {
                    *a += u32::from(*c);
                }
                n += 1;
            }
        }
        let n = n.max(1);
        *px = image::Rgba([
            (acc[0] / n) as u8,
            (acc[1] / n) as u8,
            (acc[2] / n) as u8,
            255,
        ]);
    }
    Some(out)
}

/// Портреты мест рядом с ini боя (там их ищет форк): по картинке `Bm.Captain.2<раса><лицо>i` данных игры.
fn write_avatars(res: &Res, dir: &Path, seats: &[Seat]) {
    for s in seats {
        let Some(file) = avatar_file(s.name.trim()) else {
            continue;
        };
        let key = format!(
            "Bm.Captain.2{}{}i",
            super::pilot::race(s.race),
            s.face.max(0)
        );
        let Some(pic) = res.rgba(&key).as_ref().and_then(avatar_16) else {
            println!("планетарный бой: портрета {key} нет ({})", s.name);
            continue;
        };
        if let Err(e) = pic.save_with_format(dir.join(&file), image::ImageFormat::Png) {
            println!("планетарный бой: {file}: {e}");
        }
    }
}

/// Запуск боя: `game` — установка игры (рядом с ней ищется комплект), `id` — блок `RobotsMap` (`None` — «своя» карта).
pub fn start(
    res: &Res,
    game: &Path,
    lang: &str,
    id: &str,
    map: &str,
    dif: i32,
) -> Result<Battle, String> {
    let (id, number) = menu_map(id);
    launch(
        game,
        |result| task(res, id, map, dif, lang, result),
        number,
        dif,
        Vec::new(),
        |_| {},
    )
}

/// Для текстов нужно полное имя блока, для отметки — только его цифры. У карт с диска блока нет.
fn menu_map(id: &str) -> (Option<&str>, Option<usize>) {
    (
        (!id.trim().is_empty()).then_some(id),
        super::load_battle::number(id),
    )
}

/// Отметка победы в `robotcomplate.dat` у боя кампании: номер карты
/// — блок `RobotsMap` — и сложность для [`mark`]. Правительство — признак по виду поддержки (вторая цифра ключа
/// сложности): без поддержки — как сложность 1; Террон — признак всегда 2; у боя скрипта отметки нет.
fn campaign_mark(s: &mv_proto::RobotStart) -> (Option<usize>, i32) {
    let number = matches!(s.entry, 0 | 1)
        .then(|| s.map_id.trim().parse().ok())
        .flatten()
        .filter(|&n| n < 10_000);
    let dif = if s.entry == 1 || s.difficulty % 10 == 1 {
        1
    } else {
        2
    };
    (number, dif)
}

/// Запуск боя кампании по `RobotStart`; отметка победы — [`campaign_mark`]. `seats` — места боя для портретов в составе
/// (общий бой — все его игроки, свой — только свой).
pub fn start_campaign(
    res: &Res,
    game: &Path,
    lang: &str,
    s: &mv_proto::RobotStart,
    net: Option<&NetRole>,
    name: &str,
    seats: &[Seat],
) -> Result<Battle, String> {
    let (number, dif) = campaign_mark(s);
    // PvP: итог у каждого свой — в текстах боя имя игрока этого окна, а не владельца.
    let mut s = s.clone();
    if s.net.as_ref().is_some_and(|n| n.pvp) {
        s.player = name.to_string();
    }
    launch(
        game,
        |result| campaign_task(res, &s, lang, result),
        number,
        dif,
        net.map(|r| r.args(name)).unwrap_or_default(),
        |dir| write_avatars(res, dir, seats),
    )
}

fn prepare_record(dir: &Path, net: &[String]) -> Result<(), String> {
    if net.iter().any(|arg| arg == "-record") {
        let replays = dir.join("mp").join("replays");
        std::fs::create_dir_all(&replays).map_err(|e| format!("{}: {e}", replays.display()))?;
    }
    Ok(())
}

/// Каталог одного запуска. Создание атомарно и при общем профиле двух клиентов,
/// и после повторного использования номера процесса.
fn battle_dir(base: &Path) -> std::io::Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(base)?;
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("run-{}-{n}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// Процесс боя: задание `task(файл итога)` в папке `Battle` пользователя, окно и графика — по настройкам боёв
/// ([`super::settings::robot_ini`]); `prep(папка)` — до запуска (портреты мест рядом с ini).
fn launch(
    game: &Path,
    task: impl FnOnce(&Path) -> String,
    number: Option<usize>,
    dif: i32,
    net: Vec<String>,
    prep: impl FnOnce(&Path),
) -> Result<Battle, String> {
    let Engine { exe, cwd } = engine(Some(game))?;
    let dir = super::main_menu::profile_dir()
        .ok_or("Нет папки пользователя игры.")?
        .join("Battle");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    prepare_record(&dir, &net)?;
    let dir = battle_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let result = dir.join("result.txt");
    drop_result(&result)?;
    let task_path = dir.join("task.txt");
    std::fs::write(&task_path, task(&result))
        .map_err(|e| format!("{}: {e}", task_path.display()))?;
    let ini = dir.join("matrixnet.ini");
    let ini_text = super::settings::robot_ini(crate::screen_size());
    std::fs::write(&ini, &ini_text).map_err(|e| format!("{}: {e}", ini.display()))?;
    prep(&dir);
    let mut cmd = std::process::Command::new(&exe);
    // Клиент без консоли (запуск двойным щелчком): наследовать нечего, иначе отказ «os error 50».
    cmd.current_dir(&cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .arg("-task")
        .arg(&task_path)
        .arg("-flcfg")
        .arg(&ini)
        .arg("-outdir")
        .arg(&dir);
    cmd.args(&net);
    let extra = std::env::var("MV_MATRIX_EXTRA").unwrap_or_default();
    cmd.args(extra.split_whitespace());
    println!(
        "планетарный бой: {} (папка {}) сетевой={} ini: {}",
        exe.display(),
        cwd.display(),
        !net.is_empty(),
        ini_text.lines().take(3).collect::<Vec<_>>().join(" ")
    );
    let child =
        crate::battle_screen::Process::start(cmd).map_err(|e| format!("{}: {e}", exe.display()))?;
    Ok(Battle {
        child,
        result,
        number,
        dif,
    })
}

/// Итог прошлого боя — прочь: процесс, который не запустился или вышел до строки `result` задания, своего не напишет,
/// и за итог нового сошёл бы прежний. Не удаляется — боя не будет.
fn drop_result(result: &Path) -> Result<(), String> {
    match std::fs::remove_file(result) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", result.display()))
        }
        _ => Ok(()),
    }
}

impl Battle {
    /// Бой кончился — итог (файл итога; нет файла — бой упал или не запустился).
    pub fn poll(&mut self) -> Option<Outcome> {
        self.child.poll()?;
        Some(match std::fs::read_to_string(&self.result) {
            Ok(t) => parse_result(&t),
            Err(_) => {
                crate::battle_screen::log_failure(self.result.parent().unwrap_or(Path::new("")));
                Outcome {
                    code: None,
                    time: 0,
                    stats: [0; 6],
                }
            }
        })
    }
}

/// Отметка победы в `robotcomplate.dat`: пары (значение, признак) по номеру карты; признак `L` = 2 при
/// сложности 1, иначе 1; значение `(−время) div 1000`. Признак в файле больше `L` — ничего; иначе значение := `v`, если в
/// файле 0 или признак меньше `L`, иначе `min`; признак := `L`.
/// Номер карты от 10 000 (опечатка мода) не отмечается, как и у квестов.
pub fn mark(ints: &[i32], number: usize, dif: i32, time: i64) -> Vec<i32> {
    if number >= 10_000 {
        eprintln!("robotcomplate.dat: номер карты {number} — отметки не будет");
        return ints.to_vec();
    }
    let l = if dif == 1 { 2 } else { 1 };
    let v = ((-time) / 1000) as i32;
    let mut out = ints.to_vec();
    if out.len() < 2 * (number + 1) {
        out.resize(2 * (number + 1), 0);
    }
    let (old_v, old_l) = (out[2 * number], out[2 * number + 1]);
    if old_l > l {
        return out;
    }
    out[2 * number] = if old_v == 0 || old_l < l {
        v
    } else {
        old_v.min(v)
    };
    out[2 * number + 1] = l;
    out
}

/// Записать победу в `robotcomplate.dat` папки пользователя.
pub fn save_win(number: usize, dif: i32, time: i64) -> std::io::Result<()> {
    let Some(dir) = super::main_menu::profile_dir() else {
        return Ok(());
    };
    let path = dir.join("robotcomplate.dat");
    super::menu_quest::update_wins(&path, |old| {
        let ints = mark(&super::menu_quest::read_ints(old), number, dif, time);
        Some(super::menu_quest::write_ints(&ints))
    })
}
