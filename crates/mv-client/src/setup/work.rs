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

/// Установка. Ошибка — текст: без игры дальше нельзя; моды комплекта, бои и ярлык установку не прерывают.
pub fn install(set: &Set, say: &dyn Fn(&str)) -> Result<(), String> {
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

/// Комплект с модами внутри: папка `Game` — ссылки на папки игры, копии файлов её корня и моды
/// комплекта. Итог — папка и сколько модов; модов в комплекте нет — `None`.
fn kit_mods(kit: &Path, game: &Path) -> Result<Option<(PathBuf, usize)>, String> {
    let mods = kit.join("Mods");
    let Ok(cfg) = std::fs::read(mods.join("ModCFG.txt")) else {
        return Ok(None);
    };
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
    if dir.is_dir() {
        // Повтор: ссылки снимаются, цель не трогается; настоящая папка здесь — не наша, её не стирать.
        for e in std::fs::read_dir(&dir).map_err(err)? {
            let p = e.map_err(err)?.path();
            let md = std::fs::symlink_metadata(&p).map_err(err)?;
            if md.is_dir() {
                return Err(format!("в {} не ссылка: {}", dir.display(), p.display()));
            }
            if p.is_dir() {
                std::fs::remove_dir(&p).map_err(err)?;
            } else {
                std::fs::remove_file(&p).map_err(err)?;
            }
        }
    } else {
        std::fs::create_dir(&dir).map_err(err)?;
    }
    for e in std::fs::read_dir(game).map_err(err)? {
        let e = e.map_err(err)?;
        let (from, name) = (e.path(), e.file_name());
        if name.eq_ignore_ascii_case("Mods") {
            continue;
        }
        if from.is_dir() {
            link(&dir.join(name), &from)?;
        } else {
            std::fs::copy(&from, dir.join(name)).map_err(err)?;
        }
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

/// Планетарные бои: первый запуск MatrixNet без окна — `DATA` ссылкой на игру, `CFG` копией, карты и цвета сторон из
/// данных игрока.
fn matrix_net(kit: &Path, game: &Path, say: &dyn Fn(&str)) {
    let dir = kit.join("MatrixNet");
    let exe = dir.join("MatrixNet.exe");
    if !exe.is_file() {
        return;
    }
    let lacks = || MATRIX.iter().find(|f| !dir.join(f).exists());
    if lacks().is_some() {
        say("Планетарные бои: готовлю MatrixNet — до минуты…");
        let _ = command(&exe)
            .arg("-install")
            .arg(game)
            .current_dir(&dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    match lacks() {
        None => say("Планетарные бои: MatrixNet готов."),
        Some(f) => say(&format!(
            "Планетарные бои: подготовить MatrixNet не вышло (нет {f}). Запустите один раз MatrixNet\\MatrixNet.exe — он \
             найдёт игру и всё сделает."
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
