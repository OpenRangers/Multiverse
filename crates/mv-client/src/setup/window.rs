//! Окно установки — как у MatrixNet: что нужно, путь к игре и «Обзор…», «Установить и играть», журнал. Второй раз ни о
//! чём не спрашивает; закрыть можно в любой момент.

use super::{find, work};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CreateFontW, CreateSolidBrush, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
    DrawTextW, FillRect, FrameRect, GetDC, GetDeviceCaps, HBRUSH, HDC, HFONT, InvalidateRect,
    LOGPIXELSX, ReleaseDC, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
    UpdateWindow,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, SetWindowTheme,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const TITLE: PCWSTR = w!("Multiverse: космические рейнджеры по сети");
const HEAD: &str = "Перед первым запуском нужны данные оригинальной игры «Space Rangers HD: A War Apart» («Космические \
                    рейнджеры HD: Революция»). Укажите путь к директории игры (в ней должны лежать Rangers.exe и DATA)";
const GO: &str = "Установить и играть";
const NO_GAME: &str = "Укажите папку игры";

const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | g << 8 | b << 16)
}
const BACK: COLORREF = rgb(26, 18, 34);
const TEXT: COLORREF = rgb(226, 212, 235);
const FIELD: COLORREF = rgb(44, 30, 56);
const LOG: COLORREF = rgb(18, 12, 24);
const LOG_TEXT: COLORREF = rgb(190, 160, 208);
const GREY: COLORREF = rgb(112, 98, 122);
const HOT: COLORREF = rgb(66, 40, 84);
const EDGE: COLORREF = rgb(186, 108, 214);

const ID_GO: usize = 1; // IDOK — `Enter`
const ID_CANCEL: usize = 2; // IDCANCEL — `Esc`
const ID_PATH: usize = 10;
const ID_BROWSE: usize = 11;
const ID_LINK: usize = 12;
const ID_LOG: usize = 13;
const ID_HEAD: usize = 14;
/// Строки от потока установки ждут в очереди.
const WM_LINES: u32 = WM_APP + 1;

enum Msg {
    Line(String),
    Done(Result<(), String>),
}

struct State {
    kit: PathBuf,
    main: HWND,
    path: HWND,
    browse: HWND,
    link: HWND,
    go: HWND,
    log: HWND,
    back: HBRUSH,
    field: HBRUSH,
    log_br: HBRUSH,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    /// Что о папке уже сказано: без этого каждая буква пути добавляла бы строку.
    said: String,
    /// Комплект годен для установки.
    fit: bool,
    busy: bool,
    done: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Состояние окна; `None` — ещё нет или занято (вложенное сообщение).
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

fn text_of(h: HWND) -> String {
    // SAFETY: окно своё; буфер по длине текста с местом под ноль.
    unsafe {
        let mut buf = vec![0u16; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

fn set_text(h: HWND, t: &str) {
    // SAFETY: окно своё, строка живёт до возврата.
    let _ = unsafe { SetWindowTextW(h, &HSTRING::from(t)) };
}

fn say(log: HWND, line: &str) {
    let t = HSTRING::from(format!("{line}\r\n"));
    // SAFETY: сообщения своему полю журнала; строка живёт до возврата `SendMessageW`.
    unsafe {
        let end = GetWindowTextLengthW(log) as usize;
        SendMessageW(log, EM_SETSEL, WPARAM(end), LPARAM(end as isize));
        SendMessageW(log, EM_REPLACESEL, WPARAM(0), LPARAM(t.as_ptr() as isize));
    }
}

const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_SETMARGINS: u32 = 0x00D3;

/// Окно до закрытия; итог — код программы. Установлено — запуск игры.
pub fn run(kit: PathBuf) -> i32 {
    // SAFETY: обычное окно Win32 одного потока: классы и дочерние окна живут до конца цикла сообщений.
    let done = unsafe { open(kit.clone()) }.unwrap_or(false);
    if !done {
        return 1;
    }
    let play = std::process::Command::new(kit.join(work::PLAY))
        .current_dir(&kit)
        .spawn();
    i32::from(play.is_err())
}

unsafe fn open(kit: PathBuf) -> windows::core::Result<bool> {
    unsafe {
        let _ = SetProcessDPIAware();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        let dc = GetDC(None);
        let dpi = GetDeviceCaps(dc, LOGPIXELSX).max(96);
        ReleaseDC(None, dc);
        let px = |v: i32| v * dpi / 96;
        let back = CreateSolidBrush(BACK);
        // Значок программы вшивает сборка комплекта (номер 1); без него — обычный.
        let icon = LoadIconW(inst, PCWSTR(std::ptr::without_provenance(1)))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst,
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: back,
            lpszClassName: w!("MultiverseSetup"),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&class);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut r = RECT {
            left: 0,
            top: 0,
            right: px(640),
            bottom: px(446),
        };
        AdjustWindowRectEx(&mut r, style, false, WINDOW_EX_STYLE(0))?;
        let (ww, wh) = (r.right - r.left, r.bottom - r.top);
        let x = (GetSystemMetrics(SM_CXSCREEN) - ww) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - wh) / 2;
        let main = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            TITLE,
            style,
            x.max(0),
            y.max(0),
            ww,
            wh,
            None,
            None,
            inst,
            None,
        )?;
        let font: HFONT = CreateFontW(
            -(19 * dpi / 144),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            CLEARTYPE_QUALITY.0.into(),
            0,
            w!("Segoe UI"),
        );
        let add =
            |class: PCWSTR, text: &str, st: u32, id: usize, (x, y, w, h): (i32, i32, i32, i32)| {
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    &HSTRING::from(text),
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(st),
                    px(x),
                    px(y),
                    px(w),
                    px(h),
                    main,
                    HMENU(id as *mut _),
                    inst,
                    None,
                )?;
                SendMessageW(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
                Ok::<HWND, windows::core::Error>(hwnd)
            };
        let tab = WS_TABSTOP.0;
        let button = tab | BS_OWNERDRAW as u32;
        add(w!("STATIC"), HEAD, 0, ID_HEAD, (18, 16, 604, 66))?;
        let edit = tab | WS_BORDER.0;
        let path = add(
            w!("EDIT"),
            "",
            edit | ES_AUTOHSCROLL as u32,
            ID_PATH,
            (18, 88, 500, 23),
        )?;
        let browse = add(
            w!("BUTTON"),
            "Обзор...",
            button,
            ID_BROWSE,
            (526, 87, 96, 27),
        )?;
        let link = add(
            w!("BUTTON"),
            "Ярлык Multiverse на рабочем столе",
            tab | BS_AUTOCHECKBOX as u32,
            ID_LINK,
            (18, 121, 604, 22),
        )?;
        let go = add(w!("BUTTON"), GO, button, ID_GO, (18, 150, 604, 34))?;
        let log = add(
            w!("EDIT"),
            "",
            edit | WS_VSCROLL.0 | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            ID_LOG,
            (18, 196, 604, 232),
        )?;
        // Свои цвета у флажка — только без темы; полоса прокрутки журнала — тёмная.
        let _ = SetWindowTheme(link, w!(""), w!(""));
        let _ = SetWindowTheme(log, w!("DarkMode_Explorer"), PCWSTR::null());
        SendMessageW(link, BM_SETCHECK, WPARAM(1), LPARAM(0));
        for h in [path, log] {
            let m = px(4) as isize;
            SendMessageW(h, EM_SETMARGINS, WPARAM(3), LPARAM(m | m << 16));
        }
        let (tx, rx) = mpsc::channel();
        let problem = work::kit_problem(&kit);
        let games = find::games(&kit);
        let was = work::saved_game(&kit);
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                kit,
                main,
                path,
                browse,
                link,
                go,
                log,
                back,
                field: CreateSolidBrush(FIELD),
                log_br: CreateSolidBrush(LOG),
                tx,
                rx,
                said: String::new(),
                fit: problem.is_none(),
                busy: false,
                done: false,
            });
        });
        if let Some(p) = problem {
            say(log, &p);
        }
        match games.first() {
            None => say(
                log,
                "Установленную игру найти не удалось — укажите её папку сами.",
            ),
            Some(g) => {
                let again = was.as_ref() == Some(g);
                let what = if again {
                    "Уже установлено, игра"
                } else {
                    "Нашлась игра"
                };
                say(log, &format!("{what}: {}", g.display()));
                for g in &games[1..] {
                    say(log, &format!("Есть и другая установка: {}", g.display()));
                }
                set_text(path, &g.to_string_lossy());
            }
        }
        path_changed();
        let _ = ShowWindow(main, SW_SHOW);
        let _ = UpdateWindow(main);
        let _ = SetFocus(path);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            if !IsDialogMessageW(main, &m).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        Ok(with(|s| s.done).unwrap_or(false))
    }
}

/// Путь сменился: годна ли папка — кнопке и журналу.
fn path_changed() {
    let Some((path, go, log, fit, busy)) = with(|s| (s.path, s.go, s.log, s.fit, s.busy)) else {
        return;
    };
    if busy {
        return;
    }
    let dir = PathBuf::from(text_of(path).trim().trim_matches('"'));
    let game = mv_data::is_game_dir(&dir);
    let note = if game && !work::right_version(&dir) {
        "Rangers.exe в этой папке не версии 2.1.2500 (GOG — 2.1.2500a). Обновите игру: Steam — «Проверить целостность \
         файлов», GOG Galaxy — «Проверить / восстановить»; или выберите другую папку. С этой Multiverse может работать \
         неверно."
    } else if !game && dir.as_os_str().len() > 3 && dir.is_dir() {
        "В этой папке нет Rangers.exe и DATA — это не папка игры."
    } else {
        ""
    };
    let fresh = with(|s| {
        let fresh = s.said != note;
        s.said = note.to_string();
        fresh
    });
    if fresh == Some(true) && !note.is_empty() {
        say(log, note);
    }
    set_text(go, if game { GO } else { NO_GAME });
    // SAFETY: окно своё.
    unsafe {
        let _ = EnableWindow(go, fit && game);
        let _ = InvalidateRect(go, None, true);
    }
}

fn enable(all: bool) {
    let Some(h) = with(|s| [s.path, s.browse, s.link, s.go]) else {
        return;
    };
    for h in h {
        // SAFETY: окна свои.
        unsafe {
            let _ = EnableWindow(h, all);
            let _ = InvalidateRect(h, None, true);
        }
    }
}

/// «Установить и играть»: работа — в своём потоке, строки — в журнал.
fn start() {
    let Some((set, tx, main)) = with(|s| {
        if s.busy || s.done || !s.fit {
            return None;
        }
        s.busy = true;
        // SAFETY: флажок свой.
        let on = unsafe { SendMessageW(s.link, BM_GETCHECK, WPARAM(0), LPARAM(0)) };
        let set = work::Set {
            kit: s.kit.clone(),
            game: PathBuf::from(text_of(s.path).trim().trim_matches('"')),
            shortcut: on.0 == 1,
        };
        Some((set, s.tx.clone(), s.main.0 as isize))
    })
    .flatten() else {
        return;
    };
    enable(false);
    std::thread::spawn(move || {
        let post = |m: Msg| {
            let _ = tx.send(m);
            // SAFETY: окно могло закрыться — тогда сообщение просто не дойдёт.
            let _ = unsafe { PostMessageW(HWND(main as *mut _), WM_LINES, WPARAM(0), LPARAM(0)) };
        };
        let r = work::install(&set, &|l| post(Msg::Line(l.to_string())));
        post(Msg::Done(r));
    });
}

fn lines() {
    while let Some(Some((m, log, main))) =
        with(|s| s.rx.try_recv().ok().map(|m| (m, s.log, s.main)))
    {
        match m {
            Msg::Line(l) => say(log, &l),
            Msg::Done(Ok(())) => {
                say(log, "Готово. Запускаю Multiverse.");
                with(|s| s.done = true);
                // SAFETY: окно своё.
                let _ = unsafe { PostMessageW(main, WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            Msg::Done(Err(e)) => {
                say(log, &format!("НЕ ВЫШЛО: {e}"));
                with(|s| s.busy = false);
                enable(true);
                path_changed();
            }
        }
    }
}

/// «Обзор…» — обычный выбор папки Windows.
fn browse() {
    let Some((main, path)) = with(|s| (s.main, s.path)) else {
        return;
    };
    let pick = || -> windows::core::Result<String> {
        // SAFETY: обычные вызовы оболочки в потоке окна; строку пути копируем и освобождаем.
        unsafe {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
            d.SetTitle(w!("Папка установленной Space Rangers HD: A War Apart"))?;
            d.Show(main)?;
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            Ok(s)
        }
    };
    if let Ok(p) = pick().map(|p| p.trim().to_string())
        && !p.is_empty()
    {
        set_text(path, &p);
    }
}

/// Кнопка: рамка и надпись, как плоские кнопки MatrixNet.
unsafe fn draw_button(d: &DRAWITEMSTRUCT) {
    unsafe {
        let off = d.itemState.0 & ODS_DISABLED.0 != 0;
        let down = d.itemState.0 & ODS_SELECTED.0 != 0;
        let focus = d.itemState.0 & ODS_FOCUS.0 != 0;
        let fill = CreateSolidBrush(if down { HOT } else { BACK });
        let edge = CreateSolidBrush(match (off, focus) {
            (true, _) => GREY,
            (_, true) => EDGE,
            _ => TEXT,
        });
        let mut r = d.rcItem;
        FillRect(d.hDC, &r, fill);
        FrameRect(d.hDC, &r, edge);
        SetBkMode(d.hDC, TRANSPARENT);
        SetTextColor(d.hDC, if off { GREY } else { TEXT });
        let font = SendMessageW(d.hwndItem, WM_GETFONT, WPARAM(0), LPARAM(0));
        let old = SelectObject(d.hDC, HFONT(font.0 as *mut _));
        let mut t: Vec<u16> = text_of(d.hwndItem).encode_utf16().collect();
        DrawTextW(
            d.hDC,
            &mut t,
            &mut r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(d.hDC, old);
        let _ = windows::Win32::Graphics::Gdi::DeleteObject(fill);
        let _ = windows::Win32::Graphics::Gdi::DeleteObject(edge);
    }
}

extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: параметры — от Windows по правилам каждого сообщения.
    unsafe {
        match m {
            WM_COMMAND => {
                let (id, code) = (wp.0 & 0xFFFF, (wp.0 >> 16) as u32);
                match id {
                    ID_GO => start(),
                    ID_BROWSE => browse(),
                    ID_CANCEL => {
                        let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    ID_PATH if code == EN_CHANGE => path_changed(),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_LINES => {
                lines();
                LRESULT(0)
            }
            WM_DRAWITEM => {
                draw_button(&*(lp.0 as *const DRAWITEMSTRUCT));
                LRESULT(1)
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let dc = HDC(wp.0 as *mut _);
                let who = HWND(lp.0 as *mut _);
                let look = with(|s| {
                    if who == s.log {
                        (LOG_TEXT, LOG, s.log_br)
                    } else if who == s.path {
                        (TEXT, FIELD, s.field)
                    } else {
                        (TEXT, BACK, s.back)
                    }
                });
                let Some((text, back, brush)) = look else {
                    return DefWindowProcW(h, m, wp, lp);
                };
                SetTextColor(dc, text);
                SetBkColor(dc, back);
                LRESULT(brush.0 as isize)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}
