//! Сама установка: шаги по порядку, о каждом — строка в журнал окна. Повтор безопасен: готовое не переделывается.

use std::path::{Path, PathBuf};

const GAME_MD5: &str = "b94377369b11247e40e30154f3dd1c13";
/// Программа, которую установка запускает.
pub const PLAY: &str = "Multiverse.exe";
/// Что должно быть в подготовленной папке MatrixNet.
const MATRIX: [&str; 3] = [
    "DATA\\robots.pkg",
    "CFG\\robots.dat",
    "FightsLab\\maps\\manifest.txt",
];

/// Последняя из текстур подготовки: нет её — подготовку оборвали, хотя карты могли положить руками.
const MATRIX_ART: &str = "Matrix\\IFace\\flautopan.png";

/// Что поставить.
pub struct Set {
    pub kit: PathBuf,
    pub game: PathBuf,
    /// Ярлык Multiverse на рабочем столе.
    pub shortcut: bool,
}

pub fn right_version(game: &Path) -> bool {
    let exe = std::fs::read(mv_data::ci_path(game, "Rangers.exe"));
    exe.is_ok_and(|b| super::md5::hex(&b) == GAME_MD5)
}

/// Папка игры, записанная прошлой установкой (у комплекта с модами — его папка `Game`).
pub fn saved_game(kit: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(kit.join(mv_data::GAME_TXT)).ok()?;
    mv_data::game_dir_from_text(&text).filter(|p| *p != kit.join("Game"))
}

/// Почему в эту папку комплекта ставить нельзя.
pub fn kit_problem(kit: &Path) -> Option<String> {
    if !kit.join(PLAY).is_file() {
        return Some(format!(
            "Рядом нет {PLAY}. Распакуйте архив целиком и запустите MultiverseSetup.exe из его папки."
        ));
    }
    let probe = kit.join("game.txt.tmp");
    if std::fs::write(&probe, b"").is_err() {
        return Some(format!(
            "В папку комплекта нельзя записывать: {}. Распакуйте архив в обычную папку, например C:\\Games\\Multiverse \
             (не в Program Files), и запустите установку оттуда.",
            kit.display()
        ));
    }
    let _ = std::fs::remove_file(probe);
    None
}

/// Game пересоздаётся при установке с модами. Нельзя чистить её, если в неё попадает исходная игра,
/// и нельзя ставить ссылки на папку, внутри которой расположен сам комплект.
fn separate_game(kit: &Path, game: &Path) -> Result<(), String> {
    let err = |e: std::io::Error| format!("не удалось проверить папки игры и комплекта: {e}");
    let source = game.canonicalize().map_err(err)?;
    let target = kit.join("Game");
    let destination = if target.try_exists().map_err(err)? {
        target.canonicalize().map_err(err)?
    } else {
        kit.canonicalize().map_err(err)?.join("Game")
    };
    if source.starts_with(&destination) || destination.starts_with(&source) {
        return Err(
            "Папка игры пересекается с папкой Game комплекта. Выберите исходную установку игры."
                .into(),
        );
    }
    Ok(())
}

/// Установка. Ошибка — текст: без игры дальше нельзя; моды комплекта, бои и ярлык установку не прерывают.
pub fn install(set: &Set, say: &dyn Fn(&str)) -> Result<(), String> {
    if set.kit.join("Mods/ModCFG.txt").is_file() {
        separate_game(&set.kit, &set.game)?;
    }
    if let Some(e) = kit_problem(&set.kit) {
        return Err(e);
    }
    if !mv_data::is_game_dir(&set.game) {
        return Err(format!(
            "в {} нет Rangers.exe и папки DATA",
            set.game.display()
        ));
    }
    let game = std::path::absolute(&set.game).unwrap_or_else(|_| set.game.clone());
    let play_from = match kit_mods(&set.kit, &game) {
        Ok(None) => game.clone(),
        Ok(Some((dir, n))) => {
            say(&format!("Моды комплекта: {n} — папка {}", dir.display()));
            dir
        }
        Err(e) => {
            say(&format!(
                "Моды комплекта включить не вышло ({e}) — игра пойдёт без них."
            ));
            game.clone()
        }
    };
    std::fs::write(
        set.kit.join(mv_data::GAME_TXT),
        format!("{}\r\n", play_from.display()),
    )
    .map_err(|e| format!("game.txt не записан: {e}"))?;
    say(&format!(
        "Папка игры записана: {} — игра не копируется и не меняется.",
        play_from.display()
    ));
    match saves(&set.kit) {
        Ok(0) => {}
        Ok(n) => say(&format!("Сейвов комплекта положено в «Загрузить»: {n}")),
        Err(e) => say(&format!("Сейвы комплекта скопировать не вышло: {e}")),
    }
    matrix_net(&set.kit, &game, say);
    if set.shortcut {
        match shortcut(&set.kit) {
            Ok(()) => say("Ярлык Multiverse — на рабочем столе."),
            Err(e) => say(&format!("Ярлык сделать не вышло: {e}")),
        }
    }
    Ok(())
}

fn command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: чужие программы — без окна консоли.
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Ссылка `at` на папку `to` (junction): без прав администратора и через диски.
#[cfg(windows)]
fn link(at: &Path, to: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // Пути — всегда в кавычках: `cmd` иначе разрежет `A&B`.
    let line = format!("/d /c mklink /J \"{}\" \"{}\"", at.display(), to.display());
    let done = command("cmd").raw_arg(line).output();
    match done {
        Ok(o) if o.status.success() => Ok(()),
        _ => Err(format!("нет ссылки {}", at.display())),
    }
}

#[cfg(not(windows))]
fn link(at: &Path, _: &Path) -> Result<(), String> {
    Err(format!("нет ссылки {}", at.display()))
}

/// Опись файлов, которые установщик скопировал в папку `Game` комплекта с модами.
const OURS: &str = "MultiverseSetup.files";

/// Без описи признаём старую копию только по полному совпадению содержимого.
fn identical(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    if !a.is_file() || !b.is_file() {
        return Ok(false);
    }
    let (mut a, mut b) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = ([0; 8192], [0; 8192]);
    loop {
        let n = a.read(&mut left)?;
        if n == 0 {
            return Ok(b.read(&mut right)? == 0);
        }
        b.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
    }
}

/// Всё содержимое папки `dir` прошлой установки — если оно наше: ссылки, файлы описи [`OURS`] и копии файлов корня игры
/// `game` (папки до описи). Есть чужое — отказ с его именем.
fn ours(dir: &Path, game: &Path) -> Result<Vec<PathBuf>, String> {
    let err = |e: std::io::Error| e.to_string();
    let link = |p: &Path| std::fs::symlink_metadata(p).map(|m| m.is_symlink());
    if link(dir).map_err(err)? || !dir.is_dir() {
        return Err(format!("{} — не папка комплекта", dir.display()));
    }
    let list = match std::fs::read_to_string(dir.join(OURS)) {
        Ok(files) => Some(files),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    let mut all = Vec::new();
    for e in std::fs::read_dir(dir).map_err(err)? {
        let e = e.map_err(err)?;
        let (p, name) = (e.path(), e.file_name());
        if !link(&p).map_err(err)? {
            let known = match &list {
                Some(files) => name == OURS || files.lines().any(|l| name == l),
                None => identical(&p, &game.join(&name)).map_err(err)?,
            };
            if p.is_dir() {
                return Err(format!("в {} не ссылка: {}", dir.display(), p.display()));
            }
            if !known {
                return Err(format!("в {} чужой файл: {}", dir.display(), p.display()));
            }
        }
        all.push(p);
    }
    // При отказе на занятом файле повтору нужна прежняя опись, особенно при смене игры.
    all.sort_by_key(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(OURS)));
    Ok(all)
}

/// Незаконченная опись остаётся за пределами Game и не мешает повторной установке.
fn write_inventory(kit: &Path, dir: &Path, names: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = kit.join(format!(
        ".{OURS}.{}-{}.tmp",
        std::process::id(),
        std::time::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut f = std::fs::File::create_new(&tmp)?;
    let write = f.write_all(names.as_bytes()).and_then(|()| f.sync_all());
    drop(f);
    let result = write.and_then(|()| std::fs::rename(&tmp, dir.join(OURS)));
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

/// Комплект с модами внутри: папка `Game` — ссылки на папки игры, копии файлов её корня и моды
/// комплекта. Итог — папка и сколько модов; модов в комплекте нет — `None`.
fn kit_mods(kit: &Path, game: &Path) -> Result<Option<(PathBuf, usize)>, String> {
    let mods = kit.join("Mods");
    let Ok(cfg) = std::fs::read(mods.join("ModCFG.txt")) else {
        return Ok(None);
    };
    separate_game(kit, game)?;
    let text = mv_data::modinfo::read_text(&cfg);
    let n = text.split_once("CurrentMod=").map_or(0, |(_, l)| {
        l.lines()
            .next()
            .unwrap_or("")
            .split(',')
            .filter(|m| !m.trim().is_empty())
            .count()
    });
    let dir = kit.join("Game");
    let err = |e: std::io::Error| e.to_string();
    if std::fs::symlink_metadata(&dir).is_ok() {
        // Повтор: ссылки снимаются, цель не трогается. Сперва осмотр всей папки: пока в ней есть хоть что-то чужое, не
        // убирается ничего.
        for p in ours(&dir, game)? {
            if p.is_dir() {
                std::fs::remove_dir(&p).map_err(err)?;
            } else {
                std::fs::remove_file(&p).map_err(err)?;
            }
        }
    } else {
        std::fs::create_dir(&dir).map_err(err)?;
    }
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    for e in std::fs::read_dir(game).map_err(err)? {
        let e = e.map_err(err)?;
        if e.file_name().eq_ignore_ascii_case("Mods") {
            continue;
        }
        let list = if e.path().is_dir() {
            &mut dirs
        } else {
            &mut files
        };
        list.push((e.path(), e.file_name()));
    }
    // Опись — до копий: оборвётся установка — повтор узнает свои файлы.
    let names: Vec<_> = files.iter().map(|(_, n)| n.to_string_lossy()).collect();
    write_inventory(kit, &dir, &names.join("\n")).map_err(err)?;
    for (from, name) in dirs {
        link(&dir.join(name), &from)?;
    }
    for (from, name) in files {
        std::fs::copy(&from, dir.join(name)).map_err(err)?;
    }
    link(&dir.join("Mods"), &mods)?;
    Ok(Some((dir, n)))
}

/// Сейвы комплекта — в папку сохранений игрока: только те, которых там нет.
fn saves(kit: &Path) -> std::io::Result<usize> {
    let from = kit.join("Save");
    let Some(docs) = documents().filter(|_| from.is_dir()) else {
        return Ok(0);
    };
    copy_saves(&from, &docs.join("Multiverse").join("Save"))
}

fn copy_saves(from: &Path, to: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(to)?;
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let p = e?.path();
        let save = p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("sav") || x.eq_ignore_ascii_case("mvsave"));
        let Some(name) = p.file_name().filter(|_| save && p.is_file()) else {
            continue;
        };
        if !to.join(name).exists() {
            std::fs::copy(&p, to.join(name))?;
            n += 1;
        }
    }
    Ok(n)
}

/// Сколько ждать первого запуска MatrixNet.
const MATRIX_LIMIT: std::time::Duration = std::time::Duration::from_secs(600);

/// Проверяем и запуск, и код выхода: помощник может остановиться после замены одной лишь ссылки DATA.
fn finishes(c: &mut std::process::Command, limit: std::time::Duration) -> Result<(), String> {
    let null = std::process::Stdio::null;
    let mut p = c
        .stdin(null())
        .stdout(null())
        .stderr(null())
        .spawn()
        .map_err(|e| format!("не удалось запустить MatrixNet: {e}"))?;
    let end = std::time::Instant::now() + limit;
    loop {
        if let Some(status) = p.try_wait().map_err(|e| e.to_string())? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("MatrixNet завершился с ошибкой ({status})"))
            };
        }
        if std::time::Instant::now() >= end {
            let _ = p.kill();
            let _ = p.wait();
            return Err("MatrixNet не закончил за десять минут".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Планетарные бои: первый запуск MatrixNet без окна — `DATA` ссылкой на игру, `CFG` копией, карты и цвета сторон из
/// данных игрока.
fn matrix_net(kit: &Path, game: &Path, say: &dyn Fn(&str)) {
    let dir = kit.join("MatrixNet");
    let exe = dir.join("MatrixNet.exe");
    if !exe.is_file() {
        return;
    }
    prepare_matrix(&dir, game, say, || {
        let mut c = command(&exe);
        c.arg("-install").arg(game).current_dir(&dir);
        finishes(&mut c, MATRIX_LIMIT)
    });
}

fn matrix_ready(dir: &Path, game: &Path) -> Result<(), String> {
    if let Some(f) = MATRIX.iter().find(|f| !dir.join(f).is_file()) {
        return Err(format!("нет {f}"));
    }
    // Комплект подключает DATA ссылкой, остальные данные и список карт готовит из той же игры.
    let source = game
        .join("DATA")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let linked = dir.join("DATA").canonicalize().map_err(|e| e.to_string())?;
    if linked != source {
        return Err("DATA ссылается на другую установку игры".into());
    }
    Ok(())
}

/// При прерывании после смены DATA в CFG и списке карт ещё могут лежать данные прежней игры.
const MATRIX_PENDING: &str = "MultiverseSetup.pending";

fn prepare_matrix(
    dir: &Path,
    game: &Path,
    say: &dyn Fn(&str),
    prepare: impl FnOnce() -> Result<(), String>,
) {
    let run = || -> Result<(), String> {
        let pending = dir.join(MATRIX_PENDING);
        let err = |e: std::io::Error| format!("{MATRIX_PENDING}: {e}");
        match std::fs::symlink_metadata(&pending) {
            Ok(m) if m.is_file() && m.len() == 0 => {}
            Ok(_) => return Err(format!("занято имя {MATRIX_PENDING}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if matrix_ready(dir, game).is_ok() && dir.join(MATRIX_ART).is_file() {
                    return Ok(());
                }
                std::fs::File::create_new(&pending)
                    .and_then(|f| f.sync_all())
                    .map_err(err)?;
            }
            Err(e) => return Err(err(e)),
        }
        say("Планетарные бои: готовлю MatrixNet — до минуты…");
        prepare()?;
        matrix_ready(dir, game)?;
        std::fs::remove_file(pending).map_err(err)
    };
    match run() {
        Ok(()) => say("Планетарные бои: MatrixNet готов."),
        Err(e) => say(&format!(
            "Планетарные бои: подготовить MatrixNet не вышло ({e}). Multiverse попробует ещё раз сам, когда вы его \
             запустите."
        )),
    }
}

#[cfg(windows)]
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    // SAFETY: строку выделяет Windows, она копируется и освобождается здесь же.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, HANDLE::default()).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

fn documents() -> Option<PathBuf> {
    #[cfg(windows)]
    return known_folder(&windows::Win32::UI::Shell::FOLDERID_Documents);
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
fn shortcut(kit: &Path) -> Result<(), String> {
    let desk = known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop)
        .ok_or("нет папки рабочего стола")?;
    link_file(kit, &desk.join("Multiverse.lnk")).map_err(|e| e.message())
}

#[cfg(windows)]
fn link_file(kit: &Path, at: &Path) -> windows::core::Result<()> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{HSTRING, Interface, w};
    let exe = HSTRING::from(kit.join(PLAY).as_os_str());
    // SAFETY: обычные вызовы оболочки в своём потоке; строки живут до возврата.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&exe)?;
        l.SetWorkingDirectory(&HSTRING::from(kit.as_os_str()))?;
        l.SetIconLocation(&exe, 0)?;
        l.SetDescription(w!("Multiverse — Космические рейнджеры HD по сети"))?;
        l.cast::<IPersistFile>()?
            .Save(&HSTRING::from(at.as_os_str()), true)
    }
}

#[cfg(not(windows))]
fn shortcut(_: &Path) -> Result<(), String> {
    Err("только в Windows".into())
}
