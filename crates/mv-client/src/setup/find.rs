//! Где у игрока установлена игра: записанная прошлый раз папка, GOG, Steam со всеми библиотеками, список установленных
//! программ Windows и обычные папки дисков. Сеть и съёмные диски не трогаются.

use std::path::{Path, PathBuf};

/// Папки, где обычно лежат игры, — от корня диска.
const USUAL: [&str; 7] = [
    "GOG Games",
    "Games",
    "games\\SR2",
    "Program Files (x86)\\GOG Galaxy\\Games",
    "Program Files\\GOG Galaxy\\Games",
    "Program Files (x86)\\Steam\\steamapps\\common",
    "SteamLibrary\\steamapps\\common",
];

/// Библиотеки Steam из `libraryfolders.vdf`: значения `"path"`.
pub fn steam_libraries(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|l| {
            let mut q = l.split('"').skip(1).step_by(2);
            (q.next()? == "path").then(|| q.next())?
        })
        .map(|p| PathBuf::from(p.replace("\\\\", "\\")))
        .collect()
}

fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    rd.filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// Установки игры: сперва нужной версии, без повторов.
pub fn games(kit: &Path) -> Vec<PathBuf> {
    let mut c = Vec::new();
    c.extend(super::work::saved_game(kit));
    c.extend(registry());
    for d in drives() {
        for sub in USUAL {
            c.extend(subfolders(&d.join(sub)));
        }
    }
    choose(c)
}

fn choose(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in candidates {
        let key = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
        if mv_data::is_game_dir(&p) && !out.iter().any(|o| key(o) == key(&p)) {
            out.push(p);
        }
    }
    out.sort_by_key(|p| !super::work::right_version(p));
    out
}

#[cfg(not(windows))]
fn drives() -> Vec<PathBuf> {
    vec![]
}

#[cfg(not(windows))]
fn registry() -> Vec<PathBuf> {
    vec![]
}

#[cfg(windows)]
fn drives() -> Vec<PathBuf> {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows::core::HSTRING;
    /// `DRIVE_FIXED`.
    const FIXED: u32 = 3;
    ('A'..='Z')
        .map(|c| format!("{c}:\\"))
        // SAFETY: строка корня диска живёт до возврата.
        .filter(|r| unsafe { GetDriveTypeW(&HSTRING::from(r.as_str())) } == FIXED)
        .map(PathBuf::from)
        .collect()
}

#[cfg(windows)]
fn registry() -> Vec<PathBuf> {
    use reg::{HKCU, HKLM, subkeys, text};
    let mut c = Vec::new();
    for root in [
        "SOFTWARE\\WOW6432Node\\GOG.com\\Games",
        "SOFTWARE\\GOG.com\\Games",
    ] {
        for k in subkeys(HKLM, root) {
            c.extend(text(HKLM, &format!("{root}\\{k}"), "path").map(PathBuf::from));
        }
    }
    if let Some(steam) = text(HKCU, "Software\\Valve\\Steam", "SteamPath") {
        let steam = PathBuf::from(steam.replace('/', "\\"));
        let vdf = std::fs::read_to_string(steam.join("steamapps\\libraryfolders.vdf"));
        let mut libs = vec![steam];
        libs.extend(steam_libraries(&vdf.unwrap_or_default()));
        for l in libs {
            c.extend(subfolders(&l.join("steamapps\\common")));
        }
    }
    for root in [
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
    ] {
        for k in subkeys(HKLM, root) {
            let k = format!("{root}\\{k}");
            let ours = text(HKLM, &k, "DisplayName").is_some_and(|n| {
                let n = n.to_lowercase();
                n.contains("space rangers") || n.contains("космические рейнджеры")
            });
            if ours {
                c.extend(text(HKLM, &k, "InstallLocation").map(PathBuf::from));
            }
        }
    }
    c
}

/// Чтение реестра: подключи и строковые значения; чего нет — пусто.
#[cfg(windows)]
mod reg {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey,
        RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
    };
    use windows::core::{HSTRING, PWSTR};

    pub const HKLM: HKEY = HKEY_LOCAL_MACHINE;
    pub const HKCU: HKEY = HKEY_CURRENT_USER;

    pub fn subkeys(root: HKEY, path: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut key = HKEY::default();
        // SAFETY: ключ открывается на чтение и закрывается ниже; буфер имени — по пределу Windows (255 знаков).
        unsafe {
            if RegOpenKeyExW(root, &HSTRING::from(path), 0, KEY_READ, &mut key).is_err() {
                return out;
            }
            for i in 0.. {
                let mut buf = [0u16; 256];
                let mut n = buf.len() as u32;
                let name = PWSTR(buf.as_mut_ptr());
                if RegEnumKeyExW(key, i, name, &mut n, None, PWSTR::null(), None, None).is_err() {
                    break;
                }
                out.push(String::from_utf16_lossy(&buf[..n as usize]));
            }
            let _ = RegCloseKey(key);
        }
        out
    }

    pub fn text(root: HKEY, path: &str, value: &str) -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: длина буфера передана в байтах; `RegGetValueW` ставит завершающий ноль сам.
        let r = unsafe {
            RegGetValueW(
                root,
                &HSTRING::from(path),
                &HSTRING::from(value),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if r.is_err() {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}
