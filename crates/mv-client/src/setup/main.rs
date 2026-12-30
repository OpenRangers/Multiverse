#![cfg_attr(windows, windows_subsystem = "windows")]

mod find;
mod md5;
#[cfg(windows)]
mod window;
mod work;

/// Папка комплекта — папка этой программы.
fn kit_dir() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default()
}

#[cfg(windows)]
fn attach_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: без консоли у запустившего вызов просто не удаётся.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

#[cfg(not(windows))]
fn attach_console() {}

fn main() {
    let kit = kit_dir();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("-find") => {
            attach_console();
            let games = find::games(&kit);
            games.iter().for_each(|g| println!("{}", g.display()));
            i32::from(games.is_empty())
        }
        Some("-install") => {
            attach_console();
            let game = match args.get(1) {
                Some(g) => Some(std::path::PathBuf::from(g)),
                None => find::games(&kit).into_iter().next(),
            };
            let done = game
                .ok_or_else(|| "игра не нашлась — назовите её папку".to_string())
                .and_then(|g| {
                    let set = work::Set {
                        kit,
                        game: g,
                        shortcut: false,
                    };
                    work::install(&set, &|s| println!("{s}"))
                });
            match done {
                Ok(()) => 0,
                Err(e) => {
                    println!("не вышло: {e}");
                    1
                }
            }
        }
        #[cfg(windows)]
        _ => window::run(kit),
        #[cfg(not(windows))]
        _ => 1,
    };
    std::process::exit(code);
}
