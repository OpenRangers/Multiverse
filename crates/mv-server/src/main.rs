use anyhow::Context;
use clap::Parser;
use mv_proto::{DEFAULT_PORT, Settings};
use mv_server::host;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "mv-server", about = "Выделенный сервер партии Multiverse")]
struct Args {
    /// Объявление игрокам сервера, который уже работает с той же `--save-dir`: записать и выйти. Его видят все: в партиях,
    /// боях, квестах и лобби.
    #[arg(long, value_name = "ТЕКСТ", requires = "save_dir")]
    announce: Option<String>,
    /// С `--announce`: минут до обновления сервера — у игроков идёт отсчёт. Сам сервер не остановится.
    #[arg(long, value_name = "МИНУТ", requires = "announce",
          value_parser = clap::value_parser!(u64).range(1..=1440))]
    announce_minutes: Option<u64>,
    /// Снять объявление и выйти.
    #[arg(long, requires = "save_dir", conflicts_with = "announce")]
    announce_off: bool,
    /// Число рабочих потоков мира (иначе MV_THREADS или число доступных ядер).
    #[arg(long, env = "MV_THREADS")]
    threads: Option<std::num::NonZeroUsize>,
    /// JSON-слепок мира или своё сохранение `.mvsave` (скрипты — из него, папка игры обязательна).
    #[arg(long, required_unless_present_any = ["sav", "new", "continue_last", "hub", "announce", "announce_off"])]
    world: Option<PathBuf>,
    /// Сохранение обычной игры: мир прямо из `.sav` (данные — из папки игры `--game` / `MV_GAME_DIR`).
    #[arg(long, conflicts_with = "world")]
    sav: Option<PathBuf>,
    /// Новая игра: галактика генератора с зерном `--seed` (как «Новая игра» главного меню).
    #[arg(long, conflicts_with_all = ["world", "sav"])]
    new: bool,
    /// Продолжить последнее сохранение партии в `--save-dir` (самое новое `.mvsave` по времени записи — и автосейв, и
    /// сохранение по суткам); сохранений нет — новая игра, как `--new` (с `--name`, `--race`, `--seed`). Для службы и
    /// контейнера: перезапуск сервера не теряет партию.
    #[arg(long = "continue", conflicts_with_all = ["world", "sav", "new"])]
    continue_last: bool,
    /// С `--new`: имя пилота новой игры (рейнджер в звезде игрока; первый вошедший с этим именем — он).
    #[arg(long, default_value = "Рейнджер")]
    name: String,
    /// С `--new`: раса пилота 0…4 (малок, пеленг, человек, фэянин, гаалец).
    #[arg(long, default_value_t = 2)]
    race: u8,
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,
    /// Адрес, на котором слушать.
    #[arg(long, default_value = "0.0.0.0")]
    bind: String,
    /// Зерно ГПСЧ партии.
    #[arg(long, default_value_t = 1)]
    seed: u32,
    /// Таймер хода, секунд (0 — без таймера).
    #[arg(long, default_value_t = 0)]
    timer: u64,
    /// Казна выделенной партии. Без ключа — MV_TREASURY, затем общая.
    #[arg(long, value_parser = ["shared", "private"])]
    treasury: Option<String>,
    /// Склад выделенной партии. Без ключа — MV_STORAGE, затем общий.
    #[arg(long, value_parser = ["shared", "private"])]
    storage: Option<String>,
    /// Звёздные карты выделенной партии. Без ключа — MV_MAPS, затем общие.
    #[arg(long, value_parser = ["shared", "private"])]
    maps: Option<String>,
    /// Прогресс исследования планет выделенной партии: shared — конкурирующий, private — индивидуальный.
    /// Без ключа — MV_SURVEY, затем конкурирующий.
    #[arg(long, value_parser = ["shared", "private"])]
    survey: Option<String>,
    /// Зонды и находки выделенной партии. Без ключа — MV_PROBES, затем общие.
    #[arg(long, value_parser = ["shared", "private"])]
    probes: Option<String>,
    /// Переход на сторону пиратов в выделенной партии: shared — все игроки сразу, private — каждый за себя.
    /// Без ключа — MV_CLAN_SIDE, затем все сразу.
    #[arg(long, value_parser = ["shared", "private"])]
    clan_side: Option<String>,
    /// Прогресс сюжета пиратского клана в выделенной партии. Без ключа — MV_CLAN_STORY, затем общий.
    #[arg(long, value_parser = ["shared", "private"])]
    clan_story: Option<String>,
    /// Пауза между днями автопрокрутки, мс.
    #[arg(long, default_value_t = 2500)]
    film_ms: u64,
    /// Папка установки игры: исходники скриптов `DATA/Script/*.scr` (иначе `MV_GAME_DIR`).
    #[arg(long)]
    game: Option<PathBuf>,
    /// Язык установки.
    #[arg(long, default_value = "Rus")]
    lang: String,
    /// Не исполнять скрипты.
    #[arg(long)]
    no_scripts: bool,
    /// Папка сохранений партии (сохранение игроками, автосейв, `TurnSave`); без неё сохранять нельзя.
    #[arg(long)]
    save_dir: Option<PathBuf>,
    /// Сохранение по суткам `TurnSave` раз в столько суток по номеру суток; 0 — нет.
    #[arg(long, default_value_t = 0)]
    turn_save: u32,
    /// Отладка: урон кораблей игроков кораблям не из партии ×K в космосе и в аркаде; 0 — выкл.
    #[arg(long, default_value_t = 0)]
    dev_damage: u32,
    #[arg(long)]
    mods: Option<String>,
    /// Сервер MatrixNet для общих планетарных боёв (`хост:порт`, без порта — 27950): бой идёт через его закрытую
    /// комнату, проброс порта боя игрокам не нужен (протокол 141). Без ключа — `MV_MATRIXNET`; нет и там — бой
    /// поднимает машина игрока, взявшего бой (порт 27216).
    #[arg(long)]
    matrixnet: Option<String>,
    /// Сервер с комнатами: партии, бои арены и квесты создают игроки; нужны `--game` (или
    /// `MV_GAME_DIR`) и `--save-dir`.
    #[arg(long)]
    hub: bool,
    /// С `--hub`: сколько партий одновременно. Памяти службе — около 220 МБ на партию с модами и четырьмя игроками плюс
    /// запас: столько помещается в 1 ГБ `MemoryMax` службы из `deploy/linux`.
    #[arg(long, default_value_t = 4)]
    max_parties: usize,
    /// Подключений с одного адреса, не больше (0 — без предела). Свой компьютер не ограничен. Без ключа —
    /// `MV_ADDR_CONNS`, нет и там — 32.
    #[arg(long, env = "MV_ADDR_CONNS", default_value_t = mv_server::addrs::CONNS)]
    addr_conns: usize,
    /// С `--hub`: партий, созданных с одного адреса, не больше (0 — без предела). Без ключа — `MV_ADDR_PARTIES`, нет и
    /// там — 3.
    #[arg(long, env = "MV_ADDR_PARTIES", default_value_t = mv_server::addrs::PARTIES)]
    addr_parties: usize,
    #[arg(long, value_name = "МИНУТ", env = "MV_IDLE_CLOSE",
          default_value_t = mv_server::hub::IDLE_CLOSE.as_secs() / 60,
          value_parser = clap::value_parser!(u64).range(1..=1440))]
    idle_close: u64,
    /// Через сколько минут бездействия (мышь и клавиши не тронуты) игрок считается отошедшим и ход его не ждёт; 0 — ждать всегда. Без ключа — `MV_AWAY`, нет и там — 5.
    #[arg(long, value_name = "МИНУТ", env = "MV_AWAY", default_value_t = 5,
          value_parser = clap::value_parser!(u64).range(0..=1440))]
    away: u64,
    /// С `--hub`: через сколько минут бездействия всех игроков партия сохраняется и закрывается; 0 —
    /// никогда. Без ключа — `MV_AWAY_CLOSE`, нет и там — 15.
    #[arg(long, value_name = "МИНУТ", env = "MV_AWAY_CLOSE", default_value_t = 15,
          value_parser = clap::value_parser!(u64).range(0..=1440))]
    away_close: u64,
    #[arg(long)]
    update: Option<PathBuf>,
    /// Непрерывные ходы: срок суток, мс (1000…600000), или `max`; партия начинается на паузе, пуск — у
    /// игроков. Без ключа — «по готовности».
    #[arg(long, value_parser = day_speed)]
    continuous: Option<mv_proto::DaySpeed>,
    /// Штраф за гибель: 1 — откат к сохранению, 2 — без штрафа, 3 — деньги и износ, 4 — потеря корабля,
    /// 5 — потеря персонажа, 6 — спасательная капсула. Без ключа — как в сохранении (у старых — 2).
    #[arg(long, value_parser = clap::value_parser!(u8).range(1..=6))]
    death: Option<u8>,
    /// Спасательная капсула вместе со штрафом 3 или 4; с `--death`.
    #[arg(long, requires = "death")]
    death_capsule: bool,
    /// Через сколько суток вернуть игрока, если капсулу ещё не доставили (0 — ждать).
    #[arg(long, value_parser = clap::value_parser!(u16).range(0..=365))]
    capsule_days: Option<u16>,
    /// Отладка: корпус игрока `имя:очки` при его первом входе. Не для партий.
    #[arg(long, value_parser = debug_hull)]
    debug_hull: Option<(String, i32)>,
    /// Отладка: корабль игрока `имя:сутки` гибнет в бою этих суток там, где стоит. Не для партий.
    #[arg(long, value_parser = debug_kill)]
    debug_kill: Option<(String, u32)>,
    /// Игроков в сети не больше: 2…`mv_proto::MAX_PLAYERS_TOP`; 0 — по умолчанию (32).
    #[arg(long, default_value_t = 0)]
    max_players: u32,
    /// Планетарные бои партии — PvP: игроки на случайных сторонах карты. Без ключа — кооператив.
    #[arg(long)]
    pvp_robots: bool,
    /// Бои аркады партии — все против всех. Без ключа — кооператив.
    #[arg(long)]
    pvp_arcade: bool,
    /// Награда планетарных боёв × число людей в матче. Без ключа — без множителя.
    #[arg(long)]
    robot_reward_scaled: bool,
    /// Участие в планетарных боях, текстовых квестах и боях аркады: `solo` — только инициатор, `all` — все
    /// в сети (по умолчанию), `ask` — по желанию.
    #[arg(long, value_parser = ["solo", "all", "ask"])]
    join: Option<String>,
    /// Ответ текстового квеста — абсолютным большинством, не дожидаясь всех.
    #[arg(long)]
    quest_majority: bool,
    /// Гибель в тюремном квесте — штраф размером с залог.
    #[arg(long)]
    prison_fine: bool,
}

/// `--debug-kill имя:сутки`.
fn debug_kill(s: &str) -> Result<(String, u32), String> {
    let (n, d) = s
        .rsplit_once(':')
        .ok_or_else(|| format!("ждали имя:сутки: {s}"))?;
    let d: u32 = d
        .trim()
        .parse()
        .map_err(|_| format!("сутки — число: {s}"))?;
    let n = n.trim();
    if n.is_empty() {
        return Err(format!("ждали имя: {s}"));
    }
    Ok((n.to_string(), d))
}

/// `--debug-hull имя:очки`.
fn debug_hull(s: &str) -> Result<(String, i32), String> {
    let (n, hp) = s
        .rsplit_once(':')
        .ok_or_else(|| format!("ждали имя:очки: {s}"))?;
    let hp: i32 = hp
        .trim()
        .parse()
        .map_err(|_| format!("очки корпуса — число: {s}"))?;
    let n = n.trim();
    if n.is_empty() || hp < 1 {
        return Err(format!("ждали имя и очки ≥ 1: {s}"));
    }
    Ok((n.to_string(), hp))
}

/// Скорость `--continuous`: `max` или срок суток в мс.
fn day_speed(s: &str) -> Result<mv_proto::DaySpeed, String> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("max") {
        return Ok(mv_proto::DaySpeed {
            max: true,
            ..mv_proto::DaySpeed::default()
        });
    }
    let ms: u64 = s
        .parse()
        .map_err(|_| format!("ждали срок суток в мс или max: {s}"))?;
    Ok(mv_proto::DaySpeed { ms, max: false }.clamped())
}

/// Адрес директории MatrixNet из ключа: без порта — 27950 (порт директории MatrixNet по умолчанию).
fn matrixnet_addr(s: &str) -> String {
    let s = s.trim();
    let has_port = s
        .rsplit_once(':')
        .is_some_and(|(h, p)| !h.is_empty() && !h.ends_with(':') && p.parse::<u16>().is_ok());
    if s.is_empty() || has_port {
        s.to_string()
    } else {
        format!("{s}:27950")
    }
}

/// Самое новое сохранение партии `.mvsave` в папке `dir` (по времени записи); нет — `None`.
fn last_save(dir: &std::path::Path) -> Option<PathBuf> {
    let mut saves: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == mv_server::savegame::EXT))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    saves.sort_unstable_by(|a, b| b.cmp(a));
    // Старые копии «Выход-*» писались прямо в файл. Если оборвалась запись,
    // пробуем предыдущую. Непрочитанный автосейв затирать нельзя.
    let newest = saves.first()?.1.clone();
    for (_, path) in saves {
        if path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("Выход-"))
            && let Err(e) = mv_server::savegame::read(&path)
        {
            tracing::warn!("копия при выходе {} не читается: {e:#}", path.display());
            continue;
        }
        return Some(path);
    }
    // Все нечитаемы — обычный отказ загрузки, а не новая партия.
    Some(newest)
}

fn private_treasury(key: Option<&str>, env: Option<&str>) -> anyhow::Result<bool> {
    shared_or_private("MV_TREASURY", key, env)
}

/// `shared` или `private`: ключ, затем переменная `var`, по умолчанию — общий.
fn shared_or_private(var: &str, key: Option<&str>, env: Option<&str>) -> anyhow::Result<bool> {
    match key.or(env.map(str::trim).filter(|v| !v.is_empty())) {
        None | Some("shared") => Ok(false),
        Some("private") => Ok(true),
        Some(v) => anyhow::bail!("{var}={v}: нужно shared или private"),
    }
}

impl Args {
    fn apply_death(&self, rule: &mut mv_world::death_rule::DeathRule) {
        if let Some(n) = self.death {
            *rule = host::death_rule((n, self.death_capsule));
            tracing::info!("штраф за гибель: {n}, капсула {}", self.death_capsule);
        }
        if let Some(days) = self.capsule_days {
            rule.capsule_days = days;
        }
    }

    /// Отошедшие от игры игроки: 0 — правило выключено.
    fn away_rules(&self) -> mv_server::away::AwayRules {
        let minutes = |n: u64| (n > 0).then(|| std::time::Duration::from_secs(n * 60));
        mv_server::away::AwayRules {
            after: minutes(self.away),
            close: minutes(self.away_close),
        }
    }

    fn private_treasury(&self) -> anyhow::Result<bool> {
        private_treasury(
            self.treasury.as_deref(),
            std::env::var("MV_TREASURY").ok().as_deref(),
        )
    }

    fn private_storage(&self) -> anyhow::Result<bool> {
        shared_or_private(
            "MV_STORAGE",
            self.storage.as_deref(),
            std::env::var("MV_STORAGE").ok().as_deref(),
        )
    }

    fn private_survey(&self) -> anyhow::Result<bool> {
        shared_or_private(
            "MV_SURVEY",
            self.survey.as_deref(),
            std::env::var("MV_SURVEY").ok().as_deref(),
        )
    }

    fn private_probes(&self) -> anyhow::Result<bool> {
        shared_or_private(
            "MV_PROBES",
            self.probes.as_deref(),
            std::env::var("MV_PROBES").ok().as_deref(),
        )
    }

    /// Настройки сюжета клана: сторона и прогресс у каждого свои.
    fn apply_clan(&self, world: &mut mv_world::World) -> anyhow::Result<()> {
        let of = |var: &str, key: &Option<String>| {
            shared_or_private(var, key.as_deref(), std::env::var(var).ok().as_deref())
        };
        world.set_private_clan_side(of("MV_CLAN_SIDE", &self.clan_side)?);
        world.set_private_clan_story(of("MV_CLAN_STORY", &self.clan_story)?);
        Ok(())
    }

    fn private_maps(&self) -> anyhow::Result<bool> {
        shared_or_private(
            "MV_MAPS",
            self.maps.as_deref(),
            std::env::var("MV_MAPS").ok().as_deref(),
        )
    }
}

fn main() -> anyhow::Result<()> {
    // Мир и скрипты партии считаются в этом потоке: стек — как у комнат хаба, а не 1 МБ главного потока Windows.
    std::thread::Builder::new()
        .name("mv-server".into())
        .stack_size(host::PARTY_STACK)
        .spawn(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(run())
        })?
        .join()
        .unwrap_or_else(|p| std::panic::resume_unwind(p))
}

async fn run() -> anyhow::Result<()> {
    // В журнал службы — без цветовых кодов: иначе `room{n=3}` не найти поиском.
    tracing_subscriber::fmt()
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stdout()))
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let a = Args::parse();
    if let Some(dir) = &a.save_dir {
        use mv_server::announce;
        let done = match &a.announce {
            Some(text) => Some(announce::write(dir, text, a.announce_minutes)),
            None => a.announce_off.then(|| announce::clear(dir)),
        };
        if let Some(done) = done {
            println!("{}", done.map_err(anyhow::Error::msg)?);
            return Ok(());
        }
        tokio::spawn(announce::follow(dir.clone()));
    }
    mv_world::parallel::configure(a.threads.map(|n| n.get()))?;
    mv_server::addrs::set_limits(a.addr_conns, a.addr_parties);
    mv_server::stop::listen_signals();
    let game = a.game.clone().or_else(mv_data::find_game_dir);
    if let Some(m) = a.mods.clone().or_else(|| std::env::var("MV_MODS").ok()) {
        let mut selected = mv_data::install::split_mods(&m);
        if let Some(dir) = &game {
            let root = mv_data::install::mods_dir(dir);
            selected = mv_server::hub::mods_on_disk(selected, &root, a.hub);
            selected = checked_mods(selected, |path| {
                let dir = mv_data::ci_path(&root, path);
                mv_data::modinfo::read_mod(&dir, path, &a.lang, &a.lang.to_lowercase())
            });
        }
        mv_data::install::set_mods(Some(selected));
    }
    if a.hub {
        return hub_main(&a, game).await;
    }
    // Своё сохранение уже со скриптами (`savegame::load`).
    let mut scripted = false;
    let mut history = mv_server::savegame::FilmHistory::new();
    // `--continue`: самое новое своё сохранение в папке сохранений, иначе новая игра.
    let last = if a.continue_last {
        let dir = a
            .save_dir
            .as_deref()
            .context("--continue: нужна папка сохранений --save-dir")?;
        let last = last_save(dir);
        match &last {
            Some(p) => tracing::info!("продолжение партии: {}", p.display()),
            None => tracing::info!("сохранений в {} нет — новая игра", dir.display()),
        }
        last
    } else {
        None
    };
    let new = a.new || (a.continue_last && last.is_none());
    let world_path = last.or_else(|| a.world.clone());
    let mut world = match (&a.sav, &world_path) {
        _ if new => {
            let dir = game
                .as_deref()
                .context("--new: нет папки игры (--game, MV_GAME_DIR или game.txt)")?;
            // Генератор сам ставит скрипты и делает предпрогон.
            scripted = true;
            let p = host::NewParams {
                seed: a.seed as i32,
                race: a.race.min(4),
                name: a.name.clone(),
                ..host::NewParams::default()
            };
            tracing::info!("новая игра: зерно {}, пилот «{}»…", p.seed, p.name);
            host::world_new(&p, dir, &a.lang)?
        }
        (Some(sav), _) => {
            let dir = game
                .as_deref()
                .context("--sav: нет папки игры (--game или MV_GAME_DIR)")?;
            host::world_from_sav(sav, dir, &a.lang, a.seed)?
        }
        (None, Some(path)) if path.extension().is_some_and(|e| e == "mvsave") => {
            let dir = game
                .as_deref()
                .context("--world *.mvsave: нет папки игры (--game или MV_GAME_DIR)")?;
            scripted = true;
            let (w, h) = mv_server::savegame::load_all(path, dir, &a.lang)?;
            history = h;
            w
        }
        (None, Some(path)) => {
            let text =
                std::fs::read_to_string(path).with_context(|| format!("{}", path.display()))?;
            let mut w = mv_world::World::from_p0_json(&text, a.seed)?;
            if let Some(dir) = game.as_deref() {
                w.rules.balance = host::balance_with_shop(dir, &w.rules.shop)?;
            }
            w
        }
        (None, None) => anyhow::bail!("нужен --world или --sav"),
    };
    // Строка модов и конфиг установки — для функций скриптов.
    if !new
        && !scripted
        && let Some(dir) = game.as_deref()
    {
        host::attach_install(&mut world, dir, &a.lang);
    }
    if a.no_scripts {
        tracing::info!("скрипты выключены (--no-scripts)");
    } else if !scripted
        && a.sav.is_some()
        && let Some(dir) = game.as_deref()
    {
        host::attach_imported_scripts(&mut world, dir, &a.lang);
        world.after_load();
        world.scripts_on_load();
    } else if !scripted {
        host::attach_scripts(&mut world, game.as_deref(), &a.lang);
    }
    world.set_private_treasury(a.private_treasury()?);
    world.set_private_storage(a.private_storage()?);
    world.set_private_maps(a.private_maps()?);
    world.set_private_survey(a.private_survey()?);
    world.set_private_probes(a.private_probes()?);
    a.apply_clan(&mut world)?;
    a.apply_death(&mut world.death_rule);
    tracing::info!("мир: {}", host::world_line(&world));
    let listener = tokio::net::TcpListener::bind((a.bind.as_str(), a.port))
        .await
        .with_context(|| format!("порт {}", a.port))?;
    tracing::info!("слушаю {}:{}", a.bind, a.port);
    let settings = Settings {
        turn_timer_ms: (a.timer > 0).then_some(a.timer * 1000),
        film_ms: a.film_ms,
    };
    // Бои аркады: карты арен — из папки игры.
    mv_server::serve_opts(
        listener,
        world,
        settings,
        mv_server::ServeOpts {
            away: a.away_rules(),
            game,
            lang: a.lang.clone(),
            save_dir: a.save_dir.clone(),
            turn_save: a.turn_save,
            dev_damage: a.dev_damage,
            history,
            matrixnet: a.matrixnet.as_deref().map(matrixnet_addr),
            continuous: a.continuous,
            debug_hull: a.debug_hull.clone(),
            debug_kill: a.debug_kill.clone(),
            battle: Some(std::sync::Arc::new(std::sync::atomic::AtomicU32::new({
                let join = match a.join.as_deref() {
                    Some("solo") => mv_proto::JoinMode::Solo,
                    Some("ask") => mv_proto::JoinMode::Ask,
                    _ => mv_proto::JoinMode::All,
                };
                mv_proto::ActivityRules {
                    robot: a.pvp_robots,
                    arcade: a.pvp_arcade,
                    robot_scale: a.robot_reward_scaled,
                    robot_join: join,
                    quest_join: join,
                    arcade_join: join,
                    quest_majority: a.quest_majority,
                    prison_fine: a.prison_fine,
                }
                .bits()
            }))),
            max_players: a.max_players,
            ..mv_server::ServeOpts::default()
        },
    )
    .await
}

/// `--hub`: сервер с комнатами; с `--continue` и сохранением — постоянная партия (комната 1).
async fn hub_main(a: &Args, game: Option<PathBuf>) -> anyhow::Result<()> {
    let game = game.context("--hub: нет папки игры (--game или MV_GAME_DIR)")?;
    let save_dir = a
        .save_dir
        .clone()
        .context("--hub: нужна папка сохранений --save-dir")?;
    let load = |p: &std::path::Path| mv_server::savegame::load_all(p, &game, &a.lang);
    let first = match a
        .continue_last
        .then(|| last_save(&save_dir))
        .flatten()
        .and_then(|p| mv_server::hub::permanent(&p, load))
    {
        Some((mut w, h)) => {
            w.set_private_treasury(a.private_treasury()?);
            w.set_private_storage(a.private_storage()?);
            w.set_private_maps(a.private_maps()?);
            w.set_private_survey(a.private_survey()?);
            w.set_private_probes(a.private_probes()?);
            a.apply_clan(&mut w)?;
            Some((w, h))
        }
        None => None,
    };
    let listener = tokio::net::TcpListener::bind((a.bind.as_str(), a.port))
        .await
        .with_context(|| format!("порт {}", a.port))?;
    tracing::info!(
        "хаб: слушаю {}:{}, пустая партия закрывается через {} мин, без действий игроков — через {} (0 — никогда)",
        a.bind,
        a.port,
        a.idle_close,
        a.away_close
    );
    mv_server::hub::serve_hub(
        listener,
        mv_server::hub::HubOpts {
            game,
            lang: a.lang.clone(),
            save_dir,
            matrixnet: a.matrixnet.as_deref().map(matrixnet_addr),
            max_parties: a.max_parties.max(1),
            idle: std::time::Duration::from_secs(a.idle_close * 60),
            test_world: None,
            away: a.away_rules(),
            update: a
                .update
                .clone()
                .or_else(|| std::env::var_os("MV_UPDATE").map(PathBuf::from))
                .filter(|p| !p.as_os_str().is_empty()),
        },
        first,
    )
    .await
}

/// Dependence содержит Name, а не путь к папке. Убираем только зависимые
/// моды, без перестановки остальных. Одно исключение может вызвать следующее.
fn checked_mods(
    paths: Vec<String>,
    mut read: impl FnMut(&str) -> Option<mv_data::modinfo::Mod>,
) -> Vec<String> {
    let mut entries: Vec<_> = paths.into_iter().map(|p| (read(&p), p)).collect();
    loop {
        let names: std::collections::HashSet<_> = entries
            .iter()
            .filter_map(|(m, _)| m.as_ref().map(|v| v.name.clone()))
            .collect();
        let before = entries.len();
        entries.retain(|(m, path)| {
            let Some(m) = m else { return true };
            let missing = |d: &&String| !names.contains(*d) && !mv_data::modinfo::battle_dep(d);
            if let Some(dep) = m.deps.iter().find(missing) {
                tracing::warn!("мод {path} отключён, нет зависимости «{dep}»");
                false
            } else {
                true
            }
        });
        if entries.len() == before {
            break;
        }
    }
    entries.into_iter().map(|(_, p)| p).collect()
}

#[cfg(windows)]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;
