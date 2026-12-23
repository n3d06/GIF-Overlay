#![windows_subsystem = "windows"]

use std::{
    ffi::c_void,
    fs, mem,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    slice,
};
mod clipboard;
mod dashboard;
mod decode;
mod default_apps;
mod files;
mod history;
mod ids;
mod lang;
mod loader;
mod overlay;
mod render;
mod session;
mod settings;
mod theme;
mod thumbs;
mod update;
mod util;

// Every module does `use crate::*`, so the items below are one shared namespace (the app is a
// single Win32 message loop); the modules only split the code by topic.
pub(crate) use clipboard::*;
pub(crate) use dashboard::*;
pub(crate) use default_apps::*;
pub(crate) use files::*;
pub(crate) use history::*;
pub(crate) use ids::*;
pub(crate) use loader::*;
pub(crate) use overlay::*;
pub(crate) use render::*;
pub(crate) use session::*;
pub(crate) use settings::*;
pub(crate) use theme::*;
pub(crate) use thumbs::*;
pub(crate) use update::*;
pub(crate) use util::*;

use lang::{t as tr, tf as trf};
use decode::{decode, Decoded};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, SetClipboardData, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, COPYDATASTRUCT},
        LibraryLoader::GetModuleHandleW,
        Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE},
        Registry::*,
        Threading::{CreateMutexW, GetStartupInfoW, STARTF_USESHOWWINDOW, STARTUPINFOW},
    },
    UI::{
        Controls::{Dialogs::*, *}, HiDpi::*,
        Input::KeyboardAndMouse::{GetAsyncKeyState, GetDoubleClickTime, RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_CONTROL,
            ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_SHIFT, VK_SPACE, VK_UP,
        },
        Shell::*,
        WindowsAndMessaging::*,
    },
};

const SCALES: [u32; 7] = [25, 50, 75, 100, 150, 200, 300];
const OPACITIES: [u32; 10] = [10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
const SPEEDS: [f32; 6] = [0.25, 0.5, 1.0, 1.5, 2.0, 4.0];
const SPEED_NORMAL: usize = 2; // index of 1x
const HISTORY_MAX: usize = 100;

unsafe fn register(name: &[u16], proc: WNDPROC, hinst: HINSTANCE) {
    let wc = WNDCLASSEXW {
        cbSize: mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: proc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: LoadIconW(hinst, std::ptr::without_provenance::<u16>(1)), // resource id 1 = app icon (build.rs)
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: (COLOR_WINDOW + 1) as HBRUSH, // system window color, follows the theme
        lpszMenuName: null(),
        lpszClassName: name.as_ptr(),
        hIconSm: null_mut(),
    };
    RegisterClassExW(&wc);
}

/// Single instance: the first process owns a named mutex. A later launch sends its file
/// (if any) to the running dashboard window, which opens it or comes to the front, and exits.
unsafe fn forward_to_running_instance() -> bool {
    // started by an update: the old process is still quitting, so wait for it instead of handing over
    let updated = std::env::args().any(|a| a == "--updated");
    for _ in 0..100 {
        // the handle is deliberately never closed: it lives as long as this process
        let h = CreateMutexW(null(), 0, wide("Local\\GifOverlaySingleInstance").as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        if !updated {
            break;
        }
        CloseHandle(h);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let class = wide("GifOverlayDash");
    let mut target = null_mut();
    for _ in 0..40 {
        // the first instance may still be creating its window
        target = FindWindowW(class.as_ptr(), null());
        if !target.is_null() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    if target.is_null() {
        return false;
    }
    AllowSetForegroundWindow(ASFW_ANY);
    let path: Vec<u16> = std::env::args()
        .nth(1)
        .filter(|p| fs::metadata(p).is_ok())
        .map(|p| wide(&abs_path(&p)))
        .unwrap_or_default();
    let cds = COPYDATASTRUCT { dwData: 1, cbData: (path.len() * 2) as u32, lpData: path.as_ptr() as *mut c_void };
    let mut result = 0;
    SendMessageTimeoutW(target, WM_COPYDATA, 0, &cds as *const _ as isize, SMTO_ABORTIFHUNG, 5000, &mut result);
    true
}

fn main() {
    if unsafe { forward_to_running_instance() } {
        return;
    }
    clean_old_exe();
    unsafe {
        // WIC (static image decoding) needs COM on this thread
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        *DASH.get() = Some(Dash {
            hwnd: null_mut(),
            list: null_mut(),
            sort: SORT_RECENT,
            restore: true,
            lang: None,
            upd: UpdatePrefs { auto: true, last_check: 0, notified: String::new() },
            hotkeys: true,
            empty: null_mut(),
            scale: 1.0,
            tw: 0,
            th: 0,
            items: Vec::new(),
            loading: Vec::new(),
            place: None,
            start_max: false,
            zoom: ZOOM_DEFAULT,
            wheel: 0,
            hover: Hover::default(),
        });

        let hinst = GetModuleHandleW(null());
        let (oc, dc) = (wide("GifOverlayWnd"), wide("GifOverlayDash"));
        register(&oc, Some(overlay_proc), hinst);
        register(&dc, Some(dash_proc), hinst);
        create_dash(hinst, &dc);

        // "Open With" / command line goes straight to an overlay; a bare launch shows the history.
        // The windows that were open when the app last quit come back first.
        let last = if dash().restore { parse_session(&fs::read_to_string(exe_file("session.txt")).unwrap_or_default()) } else { Vec::new() };
        let last: Vec<_> = last.into_iter().filter(|(p, _)| fs::metadata(p).is_ok()).take(WIN_MAX).collect();
        for (p, s) in &last {
            start_load_with(p, null_mut(), Some(*s));
        }
        let startup = std::env::args().any(|a| a == "--startup"); // started by the Run key at login
        match std::env::args().nth(1).filter(|p| fs::metadata(p).is_ok()) {
            Some(p) => open_gif(&p),
            None if last.is_empty() && (startup || starts_minimized()) => {
                // nothing to restore: wait in the taskbar instead of putting a window in front of the user
                show_dash_minimized();
            }
            None if last.is_empty() => show_dash(),
            None => {} // the restored windows are the app's windows; the dashboard is one click away
        }

        auto_check_update();

        let mut msg: MSG = mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.hwnd == dash().list {
                if msg.message == WM_MOUSEMOVE {
                    hover_move(msg.lParam);
                } else if msg.message == WM_MOUSEWHEEL && GetAsyncKeyState(VK_CONTROL as i32) < 0 {
                    dash_wheel((msg.wParam >> 16) as i16);
                    continue;
                }
            }
            // Ctrl+V works in every window of the app (not on key repeat),
            if msg.message == WM_KEYDOWN && msg.wParam == 0x56 && msg.lParam & (1 << 30) == 0 && GetAsyncKeyState(VK_CONTROL as i32) < 0 {
                paste();
                continue;
            }
            // Ctrl+Shift+T: reopen the window that was closed last
            if msg.message == WM_KEYDOWN && msg.wParam == 0x54 && msg.lParam & (1 << 30) == 0
                && GetAsyncKeyState(VK_CONTROL as i32) < 0 && GetAsyncKeyState(VK_SHIFT as i32) < 0
            {
                reopen_closed();
                continue;
            }
            // Ctrl+O: add images (like File > Open)
            if msg.message == WM_KEYDOWN && msg.wParam == 0x4F && msg.lParam & (1 << 30) == 0 && GetAsyncKeyState(VK_CONTROL as i32) < 0 {
                for p in open_dialog(msg.hwnd, true) {
                    open_gif(&p);
                }
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        remember_dash_place();
        if let Some(exe) = RELAUNCH.get().take() {
            let _ = std::process::Command::new(exe).arg("--updated").spawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The integer fast path must match the old float `sample` path (within rounding) for every
    /// rotation / flip combination, and be clearly faster.
    #[test]
    fn upscale_matches_float_reference() {
        let (gw, gh) = (37, 23);
        let f: Vec<u32> = (0..gw * gh).map(|i| (i as u32).wrapping_mul(2654435761) | 0x8000_0000).collect();
        for rot in 0..4u8 {
            for (fh, fv) in [(false, false), (true, false), (false, true), (true, true)] {
                let (w, h) = if rot % 2 == 1 { (50, 90) } else { (90, 50) };
                let mut fast = vec![0u32; w * h];
                upscale_into(&mut fast, (w, h), &f, (gw, gh), rot, (fh, fv));
                for y in 0..h {
                    for x in 0..w {
                        let (mut u, mut v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                        if fh { u = 1.0 - u }
                        if fv { v = 1.0 - v }
                        let (su, sv) = match rot {
                            0 => (u, v),
                            1 => (v, 1.0 - u),
                            2 => (1.0 - u, 1.0 - v),
                            _ => (1.0 - v, u),
                        };
                        let want = sample(&f, gw, gh, su * gw as f32 - 0.5, sv * gh as f32 - 0.5);
                        for s in [0, 8, 16, 24] {
                            let d = ((fast[y * w + x] >> s) & 0xFF) as i32 - ((want >> s) & 0xFF) as i32;
                            assert!(d.abs() <= 2, "rot {rot} flip {fh}/{fv} at ({x},{y}) channel {s}: {d}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn session_round_trip() {
        let s = Saved { x: -1200, y: 40, w: 640, h: 360, opacity: 70, locked: true, rot: 3, flip_h: false, flip_v: true };
        let text = format!("{}\nbroken line\n{}\n", session_line("C:\\a\tb\\x.gif", &s), session_line("D:\\y.png", &Saved { rot: 0, ..s }));
        let got = parse_session(&text);
        assert_eq!(got.len(), 2, "the damaged line is skipped");
        assert_eq!(got[0], ("C:\\a\tb\\x.gif".to_string(), s)); // a path with a tab survives
        assert_eq!(got[1].1.rot, 0);
    }

    #[test]
    fn version_compare() {
        assert!(version_parts("v1.4.3") > version_parts("1.3.5"));
        assert!(version_parts("1.10.0") > version_parts("1.9.9")); // numeric, not text, order
        assert!(version_parts("1.3.5") == version_parts("v1.3.5"));
        assert!(version_parts("v1.5.0") > version_parts("1.5.0-beta.1"));
        assert!(version_parts("v1.5.0-beta.2") > version_parts("1.5.0-beta.1"));
        assert!(version_parts("v1.5.0-beta.1") > version_parts("1.4.9"));
        assert!(version_parts("v1.10.0-beta.1") > version_parts("1.9.9"));
    }

    #[test]
    fn update_checksums() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let sums = "AAA111  GIF-Overlay-Portable.zip\r\nbbb222  GIF-Overlay-Setup-x64.exe\r\nccc333  GIF-Overlay.exe\r\n";
        assert_eq!(listed_hash(sums, "GIF-Overlay.exe").as_deref(), Some("ccc333"));
        assert_eq!(listed_hash(sums, "GIF-Overlay-Portable.zip").as_deref(), Some("aaa111"));
        assert_eq!(listed_hash(sums, "missing.exe"), None);
    }

    /// The cleanup may only delete files that are not in the history AND are old enough.
    #[test]
    fn prune_pasted_keeps_listed_and_recent_files() {
        use std::time::Duration;
        let dir = std::env::temp_dir().join(format!("gif_overlay_prune_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (listed, unlisted) = (dir.join("a.png"), dir.join("b.png"));
        fs::write(&listed, b"x").unwrap();
        fs::write(&unlisted, b"x").unwrap();
        let keep = vec![listed.to_string_lossy().to_uppercase()]; // the history compare ignores case

        prune_pasted(&dir, &keep, Duration::from_secs(3600)); // everything is younger than an hour
        assert!(listed.exists() && unlisted.exists(), "recent files must be spared");

        prune_pasted(&dir, &keep, Duration::ZERO);
        assert!(listed.exists(), "a listed file must stay");
        assert!(!unlisted.exists(), "an old unlisted file must go");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dib_gets_a_bmp_header() {
        let mut dib = vec![0u8; 40 + 4]; // BITMAPINFOHEADER + a pixel stub
        dib[0] = 40;
        dib[14] = 24;
        let bmp = dib_to_bmp(&dib).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 54); // pixels start right after the header
        assert_eq!(bmp.len(), 14 + dib.len());
    }

    /// What Explorer and chat apps read from CF_HDROP: header, wide paths each ended by NUL, final NUL.
    #[test]
    fn hdrop_layout() {
        let b = hdrop_bytes(&["C:\\a.gif".to_string(), "D:\\bé.png".to_string()]);
        assert_eq!(u32::from_le_bytes(b[0..4].try_into().unwrap()), 20); // names start right after the header
        assert_eq!(u32::from_le_bytes(b[16..20].try_into().unwrap()), 1); // wide
        let names: Vec<u16> = b[20..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16_lossy(&names), "C:\\a.gif\0D:\\bé.png\0\0");
    }

    #[test]
    fn reopen_skips_files_that_are_gone() {
        let s = |x| Saved { x, y: 0, w: 100, h: 100, opacity: 100, locked: false, rot: 0, flip_h: false, flip_v: false };
        let mut stack = vec![("old.gif".to_string(), s(1)), ("gone.gif".to_string(), s(2))];
        let got = take_closed(&mut stack, |p| p != "gone.gif").unwrap();
        assert_eq!((got.0.as_str(), got.1.x), ("old.gif", 1)); // newest first, the missing one is dropped
        assert!(stack.is_empty());
        assert!(take_closed(&mut stack, |_| true).is_none());
    }

    #[test]
    fn double_click_toggles_fit_and_actual_size() {
        let (fit, natural) = ((800, 450), (1920, 1080));
        assert_eq!(toggle_fit_size((800, 450), fit, natural), natural); // fitted -> 100%
        assert_eq!(toggle_fit_size((1920, 1080), fit, natural), fit); // 100% -> fitted
        assert_eq!(toggle_fit_size((300, 170), fit, natural), fit); // any other size -> fitted
        assert_eq!(toggle_fit_size((200, 200), (200, 200), (200, 200)), (200, 200)); // small image: nothing to switch
        assert!(is_double_click((1000, 10, 10), (1300, 12, 9), 500, 4));
        assert!(!is_double_click((1000, 10, 10), (1700, 10, 10), 500, 4), "too slow");
        assert!(!is_double_click((1000, 10, 10), (1200, 40, 10), 500, 4), "too far");
        assert!(is_double_click((u32::MAX - 100, 0, 0), (100, 0, 0), 500, 4), "the tick counter wraps");
    }

    #[test]
    fn run_key_command_starts_quietly() {
        assert_eq!(run_command(Path::new(r"C:\Apps\GIF Overlay\GIF-Overlay.exe")), "\"C:\\Apps\\GIF Overlay\\GIF-Overlay.exe\" --startup");
    }

    /// A long, thin image (800 x 2) crashed the app as soon as the mouse went over it: the resize
    /// handles and the buttons were drawn without checking that they fit. Every size must draw.
    #[test]
    fn hover_drawing_fits_any_window_size() {
        // a hidden window, so the handles get their real size from its DPI (null if that fails: DPI 0)
        let hwnd = unsafe {
            CreateWindowExW(0, wide("STATIC").as_ptr(), null(), WS_POPUP, 0, 0, 10, 10, null_mut(), null_mut(), GetModuleHandleW(null()), null())
        };
        let sizes = (1..=40).flat_map(|w| (1..=40).map(move |h| (w, h))).chain([(800, 1), (800, 2), (2, 800), (640, 360)]);
        for (w, h) in sizes {
            for (locked, maximized) in [(false, false), (true, false), (false, true)] {
                let mut a = App {
                    hwnd, frames: vec![vec![0xFF00_0000; w * h]; 2], delays: vec![100; 2], gw: w, gh: h, cur: 0, paused: false,
                    rot: 0, flip_h: false, flip_v: false, w: w as i32, h: h as i32, opacity: 100, locked, hover: true,
                    hot: Zone::Close, drag: None, path: String::new(), restore: maximized.then_some((0, 0, 100, 100)), speed: SPEED_NORMAL, last_fg: null_mut(),
                };
                render(unsafe { UiRef::from_ptr(&mut a) }); // a panic here takes the whole app down
            }
        }
        unsafe { DestroyWindow(hwnd) };
    }

    /// A file deleted from a drive that is there leaves the history; a file on a drive that is not
    /// there (an unplugged USB stick) keeps its entry until the drive is back.
    #[test]
    fn history_keeps_files_on_an_unplugged_drive() {
        assert!(file_is_gone(&std::env::temp_dir().join("gif_overlay_no_such_file.gif").to_string_lossy()));
        assert!(!file_is_gone(&std::env::current_exe().unwrap().to_string_lossy()));
        if let Some(drive) = ('F'..='Z').find(|c| fs::metadata(format!("{c}:\\")).is_err()) {
            assert!(!file_is_gone(&format!("{drive}:\\photos\\cat.gif")), "drive {drive}: is not plugged in");
        }
    }

    /// Run with `cargo test --release -- --ignored --nocapture` to compare speed at full-screen size.
    #[test]
    #[ignore]
    fn upscale_speed() {
        let (gw, gh, w, h) = (480, 270, 1920, 1080);
        let f: Vec<u32> = (0..gw * gh).map(|i| (i as u32).wrapping_mul(2654435761) | 0x8000_0000).collect();
        let mut dst = vec![0u32; w * h];
        let t = std::time::Instant::now();
        for _ in 0..20 {
            upscale_into(&mut dst, (w, h), &f, (gw, gh), 0, (false, false));
        }
        eprintln!("integer: {:?}/frame", t.elapsed() / 20);
        let t = std::time::Instant::now();
        for _ in 0..5 {
            for y in 0..h {
                for x in 0..w {
                    dst[y * w + x] = sample(&f, gw, gh, (x as f32 + 0.5) / w as f32 * gw as f32 - 0.5, (y as f32 + 0.5) / h as f32 * gh as f32 - 0.5);
                }
            }
        }
        eprintln!("float:   {:?}/frame", t.elapsed() / 5);
    }
}
