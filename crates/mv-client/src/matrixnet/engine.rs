//! Логика перенесена из лаунчера и сервера MatrixNet v1.1.2 (GNU GPL версии 2 или новее), авторы — участники проекта
//! MatrixNet. Подробнее — `NOTICE.md`.

use std::path::PathBuf;

/// Коды выхода движка: зритель ушёл по концу боя; видеокарта отказала (`FL_EXIT_SPECTATOR_DONE`, `FL_EXIT_NO_GPU`).
pub const EXIT_SPECTATOR_DONE: i32 = 20;
pub const EXIT_NO_GPU: i32 = 24;

/// Итог боя из файла `-result` (`code`, `outcome`, `time`, статистика).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Код выхода процесса (`None` — не прочитан).
    pub exit: Option<i32>,
    /// Код `Run`: 0 закрыто, 1 меню, 2 поражение, 3 победа, 4 сдача; `None` — файла итога нет.
    pub code: Option<i32>,
    pub stats: [i32; 6],
}

impl Outcome {
    /// Итог словами; окно итога закрыто крестиком или через меню (код 0 или 1, без файла — выход 0 или 1), а сервер
    /// уже сказал исход нашей стороны, — его вердикт, без статистики.
    pub fn words_with(&self, verdict: Option<bool>) -> String {
        // Зритель уходит сам по концу боя (код выхода 20), файл итога у него — «меню».
        if self.exit == Some(EXIT_SPECTATOR_DONE) {
            return "Просмотр боя окончен.".into();
        }
        let closed = match self.code {
            Some(0 | 1) => true,
            None => matches!(self.exit, Some(0 | 1) | None),
            Some(_) => false,
        };
        if closed && let Some(won) = verdict {
            return if won {
                "Победа!"
            } else {
                "Поражение."
            }
            .into();
        }
        let what = match self.code {
            Some(3) => "Победа!",
            Some(2) => "Поражение.",
            Some(4) => "Вы сдались.",
            Some(0 | 1) => "Бой закрыт.",
            _ => match self.exit {
                Some(EXIT_SPECTATOR_DONE) => "Просмотр боя окончен.",
                Some(EXIT_NO_GPU) => {
                    "Видеокарта отказала бою: экран, скорее всего, держит другая полноэкранная игра."
                }
                Some(0 | 1) => "Бой закрыт.",
                Some(c) => return format!("Игра закрылась с кодом 0x{c:08X}."),
                None => "Бой закрыт.",
            },
        };
        if self.code.is_some_and(|c| c >= 2) {
            let [t, rb, rk, tb, tk, bk] = self.stats;
            format!(
                "{what}\nВремя боя {}:{:02}. Роботов построено {rb}, уничтожено {rk}; турелей построено {tb}, \
                 уничтожено {tk}; зданий разрушено {bk}.",
                t / 60_000,
                t / 1000 % 60
            )
        } else {
            what.to_string()
        }
    }
}

/// Разбор файла итога (`# matrixnet battle result v1`).
pub fn parse_result(text: &str) -> (Option<i32>, [i32; 6]) {
    let mut code = None;
    let mut st = [0i32; 6];
    for l in text.lines() {
        let Some((k, v)) = l.split_once('=') else {
            continue;
        };
        let n = v.trim().parse::<i64>().unwrap_or(0) as i32;
        match k.trim() {
            "code" => code = v.trim().parse().ok(),
            "time" => st[0] = n,
            "robots_built" => st[1] = n,
            "robots_killed" => st[2] = n,
            "turrets_built" => st[3] = n,
            "turrets_killed" => st[4] = n,
            "buildings_killed" => st[5] = n,
            _ => {}
        }
    }
    (code, st)
}

/// Идущий бой.
pub struct Battle {
    child: crate::battle_screen::Process,
    result: PathBuf,
}

/// Папка боёв мультиплеера.
pub fn out_dir() -> Option<PathBuf> {
    crate::screens::main_menu::profile_dir().map(|p| p.join("Battle").join("mp"))
}

/// Имя места в бою (`SeatName` сервера MatrixNet): без кавычек и обратных косых, до 15 знаков.
pub fn seat_name(lobby_name: &str) -> String {
    lobby_name
        .chars()
        .filter(|c| *c != '"' && *c != '\\')
        .take(15)
        .collect()
}

/// Портреты мест рядом с ini боя: движок ищет `avatar_<имя>_16.png` по имени места (`FLAvatarBitmap`) —
/// файл кладётся и под именем лобби, и под именем места в бою (длинное имя движок режет до 15 знаков).
pub fn write_avatars(
    dir: &std::path::Path,
    avatars: &std::collections::BTreeMap<String, image::RgbaImage>,
) {
    for (name, im) in avatars {
        let rgba = mv_media::Rgba {
            w: im.width(),
            h: im.height(),
            px: im.as_raw().clone(),
        };
        let Some(pic) = crate::screens::robot_battle::avatar_16(&rgba) else {
            continue;
        };
        let mut files: Vec<String> = [name.trim().to_string(), seat_name(name.trim())]
            .iter()
            .filter_map(|n| crate::screens::robot_battle::avatar_file(n))
            .collect();
        files.dedup();
        for f in files {
            if let Err(e) = pic.save_with_format(dir.join(&f), image::ImageFormat::Png) {
                println!("мультиплеер: портрет {f}: {e}");
            }
        }
    }
}

/// Путь записи боя (`RecordPath`): `mp_<дата>_<карта>_s<сторона>.txt`, у зрителя — с `_spect`.
pub fn record_path(map: &str, side: i32, spect: bool) -> PathBuf {
    // Имя карты называет сервер боёв. Берём только имя, ограничивая и длину пути движка.
    let file = map.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem: String = file
        .rsplit_once('.')
        .map_or(file, |(s, _)| s)
        .chars()
        .take(64)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let name = format!(
        "mp_{t}_{stem}_s{side}{}.txt",
        if spect { "_spect" } else { "" }
    );
    out_dir().unwrap_or_default().join("replays").join(name)
}

pub fn launch(
    exe: &std::path::Path,
    root: &std::path::Path,
    args: Vec<String>,
) -> Result<Battle, String> {
    launch_with(exe, root, args, &Default::default())
}

/// Запуск с портретами мест.
pub fn launch_with(
    exe: &std::path::Path,
    root: &std::path::Path,
    args: Vec<String>,
    avatars: &std::collections::BTreeMap<String, image::RgbaImage>,
) -> Result<Battle, String> {
    let dir = out_dir().ok_or("Нет папки пользователя игры.")?;
    std::fs::create_dir_all(dir.join("replays")).map_err(|e| format!("{}: {e}", dir.display()))?;
    write_avatars(&dir, avatars);
    let ini = dir.join("matrixnet.ini");
    std::fs::write(
        &ini,
        crate::screens::settings::robot_ini(crate::screen_size()),
    )
    .map_err(|e| format!("{}: {e}", ini.display()))?;
    let result = dir.join("result.txt");
    let _ = std::fs::remove_file(&result);
    let mut cmd = std::process::Command::new(exe);
    // Без наследства консоли: клиент, запущенный двойным щелчком, свою консоль отпускает (`detach_console`), и
    // наследованный дескриптор ввода роняет запуск.
    cmd.current_dir(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .args(&args)
        .arg("-flcfg")
        .arg(&ini)
        .arg("-result")
        .arg(&result);
    let extra = std::env::var("MV_MATRIX_EXTRA").unwrap_or_default();
    cmd.args(extra.split_whitespace());
    // В аргументах есть жетон места и имя игрока. Они нужны только процессу боя.
    println!("мультиплеер: бой {}", exe.display());
    let child =
        crate::battle_screen::Process::start(cmd).map_err(|e| format!("{}: {e}", exe.display()))?;
    Ok(Battle { child, result })
}

impl Battle {
    /// Бой кончился — итог.
    pub fn poll(&mut self) -> Option<Outcome> {
        let Some(st) = self.child.poll()? else {
            return Some(Outcome::default());
        };
        let (code, stats) = std::fs::read_to_string(&self.result)
            .map(|t| parse_result(&t))
            .unwrap_or((None, [0; 6]));
        Some(Outcome {
            exit: st.code(),
            code,
            stats,
        })
    }
}
