//! Клиентские вызовы модов. Имена от сервера не являются
//! путями на машине игрока. Файл параметров живёт в профиле.
use std::path::{Path, PathBuf};

static GAME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Запомнить папку игры (при запуске клиента).
pub fn set_game(dir: &Path) {
    let _ = GAME.set(dir.to_path_buf());
}

pub fn local_page(path: &str, game: Option<&Path>) -> Option<PathBuf> {
    let norm = path.replace('\\', "/");
    let rest = norm
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case("mods/"))
        .map(|_| &norm[5..])?;
    let parts = mv_proto::mod_path_parts(rest)?;
    let ext = parts.last()?.rsplit_once('.')?.1.to_ascii_lowercase();
    if !matches!(ext.as_str(), "htm" | "html") {
        return None;
    }
    let game = game
        .map(Path::to_path_buf)
        .or_else(|| GAME.get().cloned())?;
    let roots = [mv_data::mods_root(&game), Some(game.join("Mods"))];
    roots
        .into_iter()
        .flatten()
        .map(|r| parts.iter().fold(r, |p, s| p.join(s)))
        .find(|p| p.is_file())
}

/// Открыть страницу [`local_page`] в браузере по умолчанию.
#[cfg(windows)]
pub fn open_page(p: &Path) -> bool {
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    use windows::core::{HSTRING, w};
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(p.as_os_str()),
            None,
            None,
            SW_SHOWNORMAL,
        )
        .0 as usize
            > 32
    }
}

#[cfg(not(windows))]
pub fn open_page(_p: &Path) -> bool {
    false
}

fn parameter_path(dir: &Path, name: &str) -> Option<PathBuf> {
    let name = name
        .strip_prefix("SpaceRangersHD\\")
        .or_else(|| name.strip_prefix("SpaceRangersHD/"))
        .unwrap_or(name);
    if !name.to_ascii_lowercase().ends_with(".txt")
        || name.eq_ignore_ascii_case("ModCFG.txt")
        || name.eq_ignore_ascii_case("CFG.txt")
        || name.eq_ignore_ascii_case("matrixnet.txt")
        || name.starts_with('.')
        || name.len() > 200
        // «~» — короткое имя Windows: `MATRIX~1.TXT` — тот же `matrixnet.txt`.
        || name.contains(['/', '\\', ':', '\0', '~'])
        || name.chars().any(char::is_control)
    {
        return None;
    }
    let stem = name.split('.').next()?.trim().to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
    ) || stem.starts_with("COM")
        || stem.starts_with("LPT")
    {
        return None;
    }
    let p = dir.join(name);
    if let Ok(md) = p.symlink_metadata() {
        // Файл под другим своим именем — тоже чужой: имя на диске должно быть тем же.
        let same = (p.canonicalize().ok())
            .and_then(|real| Some(real.file_name()?.to_str()?.eq_ignore_ascii_case(name)));
        if !md.is_file() || md.len() > 1024 * 1024 || same != Some(true) {
            return None;
        }
    }
    Some(p)
}

fn parameters(dir: &Path, file: &str, key: &str, set: Option<&str>) -> Option<String> {
    if key.is_empty()
        || key.contains(['=', '\n', '\r', '\0'])
        || set.is_some_and(|s| s.contains(['\n', '\r', '\0']))
    {
        return None;
    }
    let p = parameter_path(dir, file)?;
    let bytes = match std::fs::read(&p) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        _ => return None,
    };
    let src = std::str::from_utf8(&bytes)
        .map(|s| s.trim_start_matches('\u{feff}').to_owned())
        .unwrap_or_else(|_| mv_data::install::decode_text(&bytes));
    let mut out = Vec::new();
    let mut previous = None;
    for line in src.lines() {
        if previous.is_none()
            && let Some((name, value)) = line.split_once('=')
            && key == name
        {
            previous = Some(value.to_owned());
            if let Some(new) = set {
                out.push(format!("{key}={new}"));
                continue;
            }
        }
        out.push(line.to_owned());
    }
    if let Some(new) = set {
        if previous.is_none() {
            out.push(format!("{key}={new}"));
        }
        let data = out.join("\r\n") + "\r\n";
        if data.len() > 1024 * 1024 {
            return None;
        }
        std::fs::create_dir_all(dir).ok()?;
        std::fs::write(p, data).ok()?;
    }
    Some(previous.unwrap_or_default())
}

#[cfg(windows)]
fn confirm(question: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_YESNO, MessageBoxW,
    };
    use windows::core::{HSTRING, w};
    // SAFETY: обе строки живут до возврата из системного диалога.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(question),
            w!("Multiverse — запрос мода"),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}

#[cfg(not(windows))]
fn confirm(_: &str) -> bool {
    false
}

fn web_address(s: &str) -> bool {
    let host = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
        && s.len() <= 2048
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '"' | '<' | '>'))
}

#[cfg(windows)]
fn open_link(s: &str) -> bool {
    // Страница руководства мода — тоже с вопросом игроку: вызов пришёл от скрипта партии.
    if let Some(p) = local_page(s, None) {
        return confirm(&format!("Открыть руководство мода в браузере?\n{s}")) && open_page(&p);
    }
    if !web_address(s) || !confirm(&format!("Открыть ссылку в браузере?\n{s}"))
    {
        return false;
    }
    open_web(s)
}

/// Открыть веб-адрес в браузере по умолчанию: свой из кода или подтверждённый игроком.
#[cfg(windows)]
pub fn open_web(s: &str) -> bool {
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    use windows::core::{HSTRING, w};
    if !web_address(s) {
        return false;
    }
    // SAFETY: только веб-адрес, командная строка не строится.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(s),
            None,
            None,
            SW_SHOWNORMAL,
        )
        .0 as usize
            > 32
    }
}

#[cfg(not(windows))]
fn open_link(_s: &str) -> bool {
    false
}

#[cfg(not(windows))]
pub fn open_web(_s: &str) -> bool {
    false
}

pub fn query(name: &str, args: &[String], shift_ctrl: bool) -> Option<String> {
    Some(match (name, args) {
        ("IsShiftCtrlPressed", []) => i32::from(shift_ctrl).to_string(),
        ("GetStringFromClipboard", []) => {
            if confirm("Отправить текст буфера обмена серверу партии?")
            {
                crate::clipboard::get_text()
                    .filter(|s| s.len() <= 65536)
                    .unwrap_or_default()
            } else {
                String::new()
            }
        }
        ("SendStringToClipboard", [v]) => {
            if v.len() <= 65536
                && confirm("Заменить содержимое буфера обмена текстом от сервера партии?")
            {
                crate::clipboard::set_text(v);
            }
            String::new()
        }
        ("OpenExternalLink", [s]) => i32::from(open_link(s)).to_string(),
        ("GetParFromTxt", [file, key]) | ("SetParFromTxt", [file, key, _]) => {
            let set = args.get(2).map(String::as_str);
            crate::screens::main_menu::profile_dir()
                .and_then(|dir| {
                    let p = parameter_path(&dir, file)?;
                    let ask = match set {
                        Some(v) => format!(
                            "Мод хочет записать в файл профиля {file}:\n\n{key} = {v}\n\nРазрешить?"
                        ),
                        None => format!(
                            "Мод хочет прочитать параметр {key} из файла профиля {file}. Разрешить?"
                        ),
                    };
                    if p.file_name()? != "ModsCFG.txt" && !confirm(&ask) {
                        return None;
                    }
                    parameters(&dir, file, key, set)
                })
                .unwrap_or_default()
        }
        _ => return None,
    })
}
