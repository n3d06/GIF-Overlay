//! Version check against the latest GitHub release.

use crate::*;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION"); // stamped from the release tag by the pipeline

pub(crate) const RELEASES_URL: &str = "https://github.com/n3d06/GIF-Overlay/releases/latest";

pub(crate) const WM_UPDATE: u32 = WM_APP + 4;

pub(crate) const WM_UPDATE_READY: u32 = WM_APP + 7;

static UPDATING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) static RELAUNCH: UiCell<Option<PathBuf>> = UiCell::new(None);

fn installed() -> bool {
    exe_file("unins000.exe").exists()
}

fn update_asset() -> &'static str {
    if installed() { "GIF-Overlay-Setup-x64.exe" } else { "GIF-Overlay.exe" }
}

fn download(url: &str, to: &Path) -> Result<(), String> {
    use windows::{core::HSTRING, Win32::System::Com::Urlmon::URLDownloadToFileW};
    unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(to.as_os_str()), 0, None) }.map_err(|e| e.message())
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    out.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn listed_hash(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.trim().split_once(char::is_whitespace)?;
        (file.trim() == name).then(|| hash.to_lowercase())
    })
}

fn fetch_update(tag: &str) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("gif-overlay-update");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let base = format!("https://github.com/n3d06/GIF-Overlay/releases/download/{tag}");
    let sums_file = dir.join("SHA256SUMS.txt");
    download(&format!("{base}/SHA256SUMS.txt"), &sums_file)?;
    let asset = update_asset();
    let want = listed_hash(&fs::read_to_string(&sums_file).map_err(|e| e.to_string())?, asset).ok_or_else(|| format!("{asset} is not in this release"))?;
    let file = dir.join(asset);
    download(&format!("{base}/{asset}"), &file)?;
    let data = fs::read(&file).map_err(|e| e.to_string())?;
    if sha256_hex(&data) != want {
        let _ = fs::remove_file(&file);
        return Err("the download is damaged (checksum mismatch)".into());
    }
    Ok(file)
}

pub(crate) fn start_update(tag: String) {
    if UPDATING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let hwnd = dash().hwnd;
    unsafe { SetWindowTextW(hwnd, wide(&format!("GIF Overlay \u{2014} {}", tr("Downloading update..."))).as_ptr()) };
    let hwnd = hwnd as usize;
    std::thread::spawn(move || {
        let res = fetch_update(&tag);
        let msg = Box::into_raw(Box::new(res));
        if unsafe { PostMessageW(hwnd as HWND, WM_UPDATE_READY, 0, msg as isize) } == 0 {
            drop(unsafe { Box::from_raw(msg) });
        }
    });
}

/// Setup installs quietly and restarts the app; a portable exe is swapped and restarted.
pub(crate) unsafe fn finish_update(hwnd: HWND, res: Result<PathBuf, String>) {
    UPDATING.store(false, std::sync::atomic::Ordering::SeqCst);
    SetWindowTextW(hwnd, wide("GIF Overlay").as_ptr());
    let res = res.and_then(|file| {
        if installed() {
            let args = wide("/SILENT /SUPPRESSMSGBOXES /NORESTART /RELAUNCH=1");
            let r = ShellExecuteW(hwnd, wide("open").as_ptr(), wide(&file.to_string_lossy()).as_ptr(), args.as_ptr(), null(), SW_SHOWNORMAL);
            if r as isize <= 32 {
                return Err(format!("Setup did not start ({})", r as isize));
            }
        } else {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let old = exe.with_extension("old");
            let _ = fs::remove_file(&old);
            fs::rename(&exe, &old).map_err(|e| e.to_string())?; // a running exe can be renamed, not overwritten
            if let Err(e) = fs::copy(&file, &exe) {
                let _ = fs::rename(&old, &exe);
                return Err(e.to_string());
            }
            *RELAUNCH.get() = Some(exe);
        }
        Ok(())
    });
    match res {
        Ok(()) => {
            remember_dash_place();
            save_session();
            PostQuitMessage(0);
        }
        Err(e) => {
            let q = wide(&trf("Could not update: {}\nOpen the download page?", &[&e]));
            if MessageBoxW(hwnd, q.as_ptr(), wide(&tr("Check for updates")).as_ptr(), MB_YESNO | MB_ICONERROR) == IDYES {
                ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(RELEASES_URL).as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
        }
    }
}

pub(crate) fn clean_old_exe() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(exe.with_extension("old"));
    }
}

pub(crate) static CHECKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Comparable parts of "1.5.0" or "1.5.0-beta.2": a beta sorts before its release.
pub(crate) fn version_parts(v: &str) -> Vec<u32> {
    let v = v.trim_start_matches('v');
    let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p)));
    let mut parts: Vec<u32> = core.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    parts.resize(3, 0);
    match pre {
        None => parts.push(1),
        Some(p) => {
            parts.push(0);
            parts.extend(p.split('.').filter_map(|x| x.parse::<u32>().ok()));
        }
    }
    parts
}

/// Asks GitHub for the latest release on a worker thread (Help > Check for updates, or the quiet
/// startup check when `silent`); the tag comes back to the dashboard as WM_UPDATE.
pub(crate) fn check_update(silent: bool) {
    if CHECKING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return; // already checking
    }
    let dash_hwnd = dash().hwnd as usize;
    std::thread::spawn(move || {
        use windows::{core::HSTRING, Win32::System::Com::Urlmon::URLDownloadToFileW};
        let res: Result<String, String> = (|| {
            let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let tmp = std::env::temp_dir().join(format!("gif-overlay-latest-{ms}.json"));
            // the query string only defeats the download cache
            let url = format!("https://api.github.com/repos/n3d06/GIF-Overlay/releases/latest?t={ms}");
            unsafe { URLDownloadToFileW(None, &HSTRING::from(url.as_str()), &HSTRING::from(tmp.as_os_str()), 0, None) }
                .map_err(|e| e.message())?;
            let json = fs::read_to_string(&tmp).map_err(|e| e.to_string());
            let _ = fs::remove_file(&tmp);
            json_val(&json?, "tag_name").map(|t| t.trim_matches('"').to_string()).ok_or(tr("no release found"))
        })();
        let msg = Box::into_raw(Box::new(res));
        if unsafe { PostMessageW(dash_hwnd as HWND, WM_UPDATE, silent as usize, msg as isize) } == 0 {
            drop(unsafe { Box::from_raw(msg) });
        }
    });
}

pub(crate) fn today() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400)
}

/// Startup check, on by default (untick it in the Help menu), at most once a day. It is quiet:
/// see `show_update_result`.
pub(crate) fn auto_check_update() {
    if dash().upd.auto && today() > dash().upd.last_check {
        check_update(true);
    }
}

/// `silent` is the daily check: no message unless a version the user has not been told about yet is out.
pub(crate) unsafe fn show_update_result(hwnd: HWND, mut res: Result<String, String>, silent: bool) {
    CHECKING.store(false, std::sync::atomic::Ordering::SeqCst);
    if silent {
        let mut d = dash();
        if res.is_ok() {
            d.upd.last_check = today(); // a failed check (offline) is retried at the next start
        }
        match res {
            Ok(tag) if version_parts(&tag) > version_parts(VERSION) && tag != d.upd.notified => d.upd.notified = tag,
            _ => {
                write_settings(saved_opacity());
                return;
            }
        }
        write_settings(saved_opacity());
        res = Ok(d.upd.notified.clone()); // fall through to the same message as the manual check
    }
    let title = wide(&tr("Check for updates"));
    match res {
        Ok(tag) if version_parts(&tag) > version_parts(VERSION) => {
            let q = wide(&trf("Version {} is available (you have {}).\nUpdate now?", &[tag.trim_start_matches('v'), VERSION]));
            if MessageBoxW(hwnd, q.as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONINFORMATION) == IDYES {
                start_update(tag);
            }
        }
        Ok(_) => {
            let m = wide(&trf("You are up to date (version {}).", &[VERSION]));
            MessageBoxW(hwnd, m.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION);
        }
        Err(e) => {
            let m = wide(&trf("Could not check for updates: {}", &[&e]));
            MessageBoxW(hwnd, m.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
        }
    }
}

