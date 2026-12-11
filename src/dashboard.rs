//! The dashboard window: history list, menu bar and window procedure.

use crate::*;

pub(crate) const ISSUES_URL: &str = "https://github.com/n3d06/GIF-Overlay/issues";

pub(crate) const EMPTY_TEXT: &str = "No history yet\r\nUse File > Add image or drop an image here.";

pub(crate) const SORT_RECENT: u8 = 0;

pub(crate) const SORT_NAME: u8 = 1;

pub(crate) const SORT_NAME_DESC: u8 = 2;

pub(crate) const SORT_SIZE_DESC: u8 = 3; // largest file first

pub(crate) const SORT_SIZE_ASC: u8 = 4;

/// The "check for updates automatically" choice and what it remembers (settings.json).
pub(crate) struct UpdatePrefs {
    pub(crate) auto: bool, // on unless the user turns it off (Help menu)
    pub(crate) last_check: u64, // day number (days since 1970) of the last successful check
    pub(crate) notified: String, // newest version the user has already been told about
}

pub(crate) struct Dash {
    pub(crate) hwnd: HWND,
    pub(crate) list: HWND,
    pub(crate) sort: u8, // one of the SORT_* values (the View menu order)
    pub(crate) restore: bool, // reopen the last session's windows at start (File menu)
    pub(crate) lang: Option<usize>, // chosen language (index into lang::CODES); None follows the system
    pub(crate) upd: UpdatePrefs,
    pub(crate) hotkeys: bool, // Ctrl+Alt+G / Ctrl+Alt+L from any app (Window menu); on unless turned off
    pub(crate) empty: HWND,
    pub(crate) scale: f32, // DPI / 96
    pub(crate) tw: usize,  // thumbnail size in pixels
    pub(crate) th: usize,
    pub(crate) items: Vec<Thumb>,
    pub(crate) loading: Vec<String>, // files being decoded on worker threads
    pub(crate) place: Option<DashPlace>, // where the dashboard was when it was last closed (settings.json)
    pub(crate) start_max: bool, // the first show maximizes it (it was maximized when closed, or a shortcut asks for it)
}

/// The dashboard's normal (not maximized) rectangle in workspace coordinates, and whether it was maximized.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct DashPlace {
    pub(crate) rect: [i32; 4], // left, top, right, bottom
    pub(crate) max: bool,
}

impl DashPlace {
    /// "left,top,right,bottom,max" as kept in settings.json.
    pub(crate) fn to_setting(self) -> String {
        let [l, t, r, b] = self.rect;
        format!("{l},{t},{r},{b},{}", self.max as u8)
    }

    pub(crate) fn parse(s: &str) -> Option<DashPlace> {
        let v: Vec<i32> = s.trim_matches('"').split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
        let &[l, t, r, b, m] = v.as_slice() else { return None };
        (r - l >= 100 && b - t >= 100 && (0..=1).contains(&m)).then_some(DashPlace { rect: [l, t, r, b], max: m == 1 })
    }
}

pub(crate) static DASH: UiCell<Option<Dash>> = UiCell::new(None);

pub(crate) fn dash() -> &'static mut Dash {
    DASH.get().as_mut().unwrap()
}

pub(crate) fn refresh_dash() {
    let d = dash();
    let keep_selected = selected_paths(); // an image opening or closing must not wipe a Ctrl+click selection
    let mut history = history_read().unwrap_or_default();
    // forget entries whose file is gone; an unplugged drive keeps its entries (they are only hidden)
    let before = history.len();
    history.retain(|p| !file_is_gone(p));
    if history.len() != before {
        history_save(&history);
    }
    let mut old = mem::take(&mut d.items);
    let mut missing = Vec::new();
    d.items = history
        .into_iter()
        .filter(|p| fs::metadata(p).is_ok())
        .filter_map(|p| match old.iter().position(|t| t.path == p) {
            Some(i) => Some(old.swap_remove(i)), // keep what is already built (or still being built)
            None => {
                let t = placeholder_thumb(&p, d.tw, d.th)?;
                missing.push(p);
                Some(t)
            }
        })
        .collect();
    match d.sort {
        SORT_NAME => d.items.sort_by_key(|t| t.name.to_lowercase()),
        SORT_NAME_DESC => d.items.sort_by_key(|t| std::cmp::Reverse(t.name.to_lowercase())),
        SORT_SIZE_DESC => d.items.sort_by_key(|t| std::cmp::Reverse(t.size)),
        SORT_SIZE_ASC => d.items.sort_by_key(|t| t.size),
        _ => {} // SORT_RECENT keeps the history order, which is newest first
    }
    if !missing.is_empty() {
        // built in the order they are shown, so the top of the list fills in first
        spawn_thumbs(d.items.iter().filter(|t| missing.contains(&t.path)).map(|t| t.path.clone()).collect());
    }
    // item i of the list shows image i of its image list, both in the order of d.items (on_thumb relies on it)
    unsafe {
        // emptying the list puts it back at the top: note how far down it was, to go back there after
        // (otherwise opening or closing an image would throw the view back to the top)
        let mut top = POINT { x: 0, y: 0 };
        SendMessageW(d.list, LVM_GETORIGIN, 0, &mut top as *mut POINT as isize);
        SendMessageW(d.list, LVM_DELETEALLITEMS, 0, 0);
        let himl = ImageList_Create(d.tw as i32, d.th as i32, ILC_COLOR32, d.items.len() as i32, 4);
        for t in &d.items {
            let bmp = thumb_bitmap(d, t);
            ImageList_Add(himl, bmp, null_mut());
            DeleteObject(bmp);
        }
        let prev = SendMessageW(d.list, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, himl as isize);
        if prev != 0 {
            ImageList_Destroy(prev as HIMAGELIST);
        }
        for (i, t) in d.items.iter().enumerate() {
            let label = if is_open(&t.path) { trf("{} (open)", &[&t.name]) } else { t.name.clone() };
            let mut name = wide(&label);
            let mut it: LVITEMW = mem::zeroed();
            it.mask = LVIF_TEXT | LVIF_IMAGE;
            it.iItem = i as i32;
            it.iImage = i as i32;
            it.pszText = name.as_mut_ptr();
            SendMessageW(d.list, LVM_INSERTITEMW, 0, &it as *const _ as isize);
            if keep_selected.contains(&t.path) {
                let mut st: LVITEMW = mem::zeroed();
                st.stateMask = LVIS_SELECTED;
                st.state = LVIS_SELECTED;
                SendMessageW(d.list, LVM_SETITEMSTATE, i, &st as *const _ as isize);
            }
        }
        let mut now = POINT { x: 0, y: 0 };
        SendMessageW(d.list, LVM_GETORIGIN, 0, &mut now as *mut POINT as isize);
        SendMessageW(d.list, LVM_SCROLL, 0, (top.y - now.y) as isize); // stops at the end if the list got shorter
        ShowWindow(d.empty, if d.items.is_empty() { SW_SHOW } else { SW_HIDE });
        EnableMenuItem(GetMenu(d.hwnd), IDC_CLEAR as u32, MF_BYCOMMAND | if !d.items.is_empty() { MF_ENABLED } else { MF_GRAYED });
    }
}

/// The picture of a history item in the list: its thumbnail, with the green dot while it is open.
unsafe fn thumb_bitmap(d: &Dash, t: &Thumb) -> HBITMAP {
    let mut px = t.px.clone(); // the dot is drawn on a copy so the cached thumbnail stays clean
    if is_open(&t.path) {
        draw_open_badge(&mut px, d.tw, d.scale);
    }
    CreateBitmap(d.tw as i32, d.th as i32, 1, 32, px.as_ptr() as *const c_void)
}

/// Is this file shown in an image window right now?
fn is_open(path: &str) -> bool {
    overlays().iter().any(|&p| unsafe { (*p).path.eq_ignore_ascii_case(path) })
}

pub(crate) fn show_dash() {
    refresh_dash();
    unsafe {
        let d = dash();
        if mem::take(&mut d.start_max) {
            ShowWindow(d.hwnd, SW_SHOWMAXIMIZED);
        } else {
            ShowWindow(d.hwnd, SW_SHOW);
            if IsIconic(d.hwnd) != 0 {
                ShowWindow(d.hwnd, SW_RESTORE); // back to normal or maximized, whichever it was before
            }
        }
        SetForegroundWindow(d.hwnd);
        SetFocus(d.list);
    }
}

/// In the taskbar without taking focus; a click on it brings back the saved size (maximized if it was).
pub(crate) fn show_dash_minimized() {
    refresh_dash();
    unsafe {
        let d = dash();
        let mut wp: WINDOWPLACEMENT = mem::zeroed();
        wp.length = mem::size_of::<WINDOWPLACEMENT>() as u32;
        GetWindowPlacement(d.hwnd, &mut wp);
        wp.showCmd = SW_SHOWMINNOACTIVE as u32;
        if mem::take(&mut d.start_max) {
            wp.flags |= WPF_RESTORETOMAXIMIZED;
        }
        SetWindowPlacement(d.hwnd, &wp);
    }
}

pub(crate) fn selected() -> Option<usize> {
    let i = unsafe { SendMessageW(dash().list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize) };
    (i >= 0).then_some(i as usize)
}

pub(crate) fn item_path(i: usize) -> Option<String> {
    dash().items.get(i).map(|t| t.path.clone())
}

/// Every selected thumbnail (Ctrl+click, Shift+click, Ctrl+A), in list order.
pub(crate) fn selected_paths() -> Vec<String> {
    let mut paths = Vec::new();
    let mut i = usize::MAX; // -1: start from the top
    loop {
        let next = unsafe { SendMessageW(dash().list, LVM_GETNEXTITEM, i, LVNI_SELECTED as isize) };
        // the list answers with a bigger index each time; anything else (no list yet) ends the walk
        if next < 0 || (i != usize::MAX && next as usize <= i) {
            return paths;
        }
        i = next as usize;
        paths.extend(item_path(i));
    }
}

/// A group of files is opened like a drop: at most 10 at once.
pub(crate) fn open_all(paths: &[String]) {
    for p in paths.iter().take(10) {
        open_gif(p);
    }
}

pub(crate) fn remove_items(paths: &[String]) {
    if let Some(mut h) = history_read() {
        h.retain(|p| !paths.iter().any(|q| q.eq_ignore_ascii_case(p)));
        history_save(&h); // one write for the whole selection
    }
    refresh_dash();
}

pub(crate) fn layout() {
    let d = dash();
    if d.list.is_null() {
        return; // WM_SIZE can arrive before the children exist
    }
    let s = |v: f32| (v * d.scale) as i32;
    let (w, h) = {
        let mut r: RECT = unsafe { mem::zeroed() };
        unsafe { GetClientRect(d.hwnd, &mut r) };
        (r.right, r.bottom)
    };
    let list_h = h;
    unsafe {
        MoveWindow(d.list, 0, 0, w, list_h, 1);
        MoveWindow(d.empty, 0, list_h / 2 - s(24.0), w, s(48.0), 1);
    }
}

/// Right-click menu of the list: item actions when the click lands on a thumbnail, otherwise
/// Add / Paste. `lp` is the screen position, or -1 when opened from the keyboard (Menu / Shift+F10).
pub(crate) fn context_menu_dash(hwnd: HWND, lp: LPARAM) {
    unsafe {
        let list = dash().list;
        let (mut pt, item) = if lp == -1 {
            let i = selected();
            let mut r: RECT = mem::zeroed();
            if let Some(i) = i {
                SendMessageW(list, LVM_GETITEMRECT, i, &mut r as *mut RECT as isize); // r.left = 0 = LVIR_BOUNDS
            }
            (POINT { x: r.left + 8, y: r.top + 8 }, i)
        } else {
            let mut pt = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
            ScreenToClient(list, &mut pt);
            let mut hit: LVHITTESTINFO = mem::zeroed();
            hit.pt = pt;
            SendMessageW(list, LVM_HITTEST, 0, &mut hit as *mut LVHITTESTINFO as isize);
            (pt, (hit.iItem >= 0 && hit.flags & (LVHT_ONITEMICON | LVHT_ONITEMLABEL) != 0).then_some(hit.iItem as usize))
        };
        ClientToScreen(list, &mut pt);
        let menu = CreatePopupMenu();
        let add = |flags: u32, id: usize, text: &str| {
            AppendMenuW(menu, flags, id, wide(&tr(text)).as_ptr());
        };
        // the menu acts on the whole selection when the item under the cursor is part of it
        let sel = selected_paths();
        let paths = match item.and_then(item_path) {
            Some(p) if sel.contains(&p) => sel,
            Some(p) => vec![p],
            None => Vec::new(),
        };
        if let Some(i) = item {
            let exists = paths.len() == 1 && Path::new(&dash().items[i].path).exists();
            add(MF_STRING, IDM_OPEN, "Open");
            add(MF_STRING | if exists { 0 } else { MF_GRAYED }, IDM_FOLDER, "Show in folder");
            add(MF_STRING, IDM_COPYFILE, "Copy file");
            add(MF_STRING, IDM_COPYPATH, "Copy path");
            add(MF_SEPARATOR, 0, "");
            add(MF_STRING, IDM_REMOVE, "Remove from history");
            SetMenuDefaultItem(menu, IDM_OPEN as u32, 0); // double-click action in bold
        } else {
            add(MF_STRING, IDM_ADD, "Add image");
            add(MF_STRING, IDM_PASTE, "Paste image or link\tCtrl+V");
        }
        // the list can be refreshed while the menu is open, so the paths were taken before it, not the indexes
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(menu);
        match id as usize {
            IDM_OPEN => open_all(&paths),
            IDM_FOLDER if paths.len() == 1 => show_in_folder(&paths[0]),
            IDM_COPYFILE => copy_files(hwnd, &paths),
            IDM_COPYPATH if !paths.is_empty() => copy_text(hwnd, &paths.join("\r\n")),
            IDM_REMOVE => remove_items(&paths),
            IDM_ADD => {
                for p in open_dialog(hwnd, true) {
                    open_gif(&p);
                }
            }
            IDM_PASTE => paste(),
            _ => {}
        }
    }
}

pub(crate) unsafe extern "system" fn dash_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            layout();
            0
        }
        WM_SETFOCUS => {
            SetFocus(dash().list);
            0
        }
        WM_ERASEBKGND => {
            let mut r: RECT = mem::zeroed();
            GetClientRect(hwnd, &mut r);
            FillRect(wp as HDC, &r, theme::bg_brush());
            1
        }
        WM_GETMINMAXINFO => {
            // keep the menu bar from wrapping
            (*(lp as *mut MINMAXINFO)).ptMinTrackSize.x = (560.0 * dash().scale) as i32;
            0
        }
        WM_COMMAND if (IDM_THEME_BASE..=IDM_THEME_BASE + 2).contains(&(wp & 0xFFFF)) => {
            set_theme(hwnd, ((wp & 0xFFFF) - IDM_THEME_BASE) as u8);
            0
        }
        WM_SETTINGCHANGE if theme::pref() == theme::AUTO && is_color_change(lp) => {
            reapply_theme(hwnd);
            0
        }
        WM_UAHDRAWMENU if theme::dark() => {
            theme::draw_menubar(hwnd, lp);
            1
        }
        WM_UAHDRAWMENUITEM if theme::dark() => {
            theme::draw_menu_item(lp);
            1
        }
        WM_NCPAINT | WM_NCACTIVATE => {
            let r = DefWindowProcW(hwnd, msg, wp, lp);
            if theme::dark() {
                theme::paint_menubar_line(hwnd);
            }
            r
        }
        WM_COMMAND if wp & 0xFFFF == IDC_BUG => {
            ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(ISSUES_URL).as_ptr(), null(), null(), SW_SHOWNORMAL);
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_HOW_TO => {
            show_how_to(hwnd);
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_CLEAR => {
            clear_history(hwnd);
            0
        }
        WM_COMMAND if (IDM_SORT_RECENT..=IDM_SORT_LAST).contains(&(wp & 0xFFFF)) => {
            set_sort(hwnd, wp);
            0
        }
        WM_COMMAND if (IDM_LANG_BASE..=IDM_LANG_BASE + lang::NAMES.len()).contains(&(wp & 0xFFFF)) => {
            set_language(hwnd, (wp & 0xFFFF).checked_sub(IDM_LANG_BASE + 1)); // first entry = system default
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_AUTOUPD => {
            toggle_auto_update(hwnd);
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_RESTORE => {
            toggle_restore(hwnd);
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_PASTE => {
            paste();
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_UPDATE => {
            check_update(false);
            0
        }
        WM_UPDATE => {
            show_update_result(hwnd, *Box::from_raw(lp as *mut Result<String, String>), wp != 0);
            0
        }
        // the Window menu (3rd of the bar) lists the open images each time it opens
        WM_INITMENUPOPUP if lp & 0xFFFF == 2 && (lp >> 16) & 0xFFFF == 0 => {
            fill_window_menu(wp);
            0
        }
        WM_COMMAND if (IDC_WIN_BASE..IDC_WIN_BASE + WIN_MAX).contains(&(wp & 0xFFFF)) => {
            if let Some(&p) = overlays().get((wp & 0xFFFF) - IDC_WIN_BASE) {
                show_overlay(&mut *p);
            }
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_WIN_TOGGLE => {
            toggle_all();
            0
        }
        WM_HOTKEY => {
            if wp == 2 {
                toggle_lock_all();
            } else {
                toggle_all();
            }
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_WIN_LOCK => {
            toggle_lock_all();
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_WIN_HOTKEYS => {
            toggle_hotkeys();
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_WIN_REOPEN => {
            reopen_closed();
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_AUTOSTART => {
            toggle_autostart(hwnd);
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_WIN_MIN => {
            for p in overlays().clone() {
                minimize(&mut *p);
            }
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_WIN_RESTORE => {
            for p in overlays().clone() {
                show_overlay(&mut *p);
            }
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_WIN_CLOSE => {
            // destroying a window edits `overlays()`, so collect the handles first
            let all: Vec<usize> = overlays().iter().map(|&p| (*p).hwnd as usize).collect();
            for h in all {
                DestroyWindow(h as HWND);
            }
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_QUIT_APP => {
            save_session();
            PostQuitMessage(0);
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_DEFAULT => {
            open_default_apps();
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_ADD => {
            for p in open_dialog(hwnd, true) {
                open_gif(&p);
            }
            0
        }
        WM_NOTIFY => {
            on_list_notify(hwnd, lp);
            0
        }
        WM_CONTEXTMENU => {
            if wp as HWND == dash().list {
                context_menu_dash(hwnd, lp);
            }
            0
        }
        // keep the empty-state label on the list's background
        WM_CTLCOLORSTATIC => {
            SetBkColor(wp as HDC, theme::window_bg());
            SetTextColor(wp as HDC, theme::text_dim());
            theme::bg_brush() as LRESULT
        }
        WM_DROPFILES => {
            for p in dropped_files(wp) {
                open_gif(&p);
            }
            0
        }
        WM_LOADED => {
            finish_load(*Box::from_raw(lp as *mut Loaded));
            0
        }
        WM_THUMB => {
            on_thumb(lp);
            0
        }
        WM_FETCHED => {
            if dash().loading.is_empty() {
                SetWindowTextW(hwnd, wide("GIF Overlay").as_ptr());
            }
            match *Box::from_raw(lp as *mut Result<String, String>) {
                Ok(p) => open_gif(&p),
                Err(e) => show_error(&e),
            }
            0
        }
        // a second launch hands over its file (or nothing) instead of starting another process
        WM_COPYDATA => {
            on_copydata(lp);
            1
        }
        WM_ENDSESSION if wp != 0 => {
            remember_dash_place(); // signing out or shutting down: the process ends without WM_CLOSE
            0
        }
        WM_CLOSE => {
            remember_dash_place();
            // With overlays on screen the dashboard just hides; otherwise closing it quits.
            if !overlays().is_empty() {
                ShowWindow(hwnd, SW_HIDE);
            } else {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn show_how_to(hwnd: HWND) {
    // one translated line per entry; "" is a blank line between the sections
    const LINES: [&str; 23] = [
        "OPEN AN IMAGE",
        "\u{2022} Use File > Add image, drop a file here, or double-click a thumbnail.",
        "\u{2022} Ctrl+V pastes a screenshot, a copied file, or an image link (http / https).",
        "\u{2022} Right-click a thumbnail: Open, Show in folder, Copy file (Ctrl+C), Copy path, Remove (Delete).",
        "\u{2022} Ctrl+click or Shift+click selects several thumbnails (Ctrl+A selects all). Enter opens them, Delete removes them, Ctrl+C copies the files.",
        "\u{2022} Right-click an empty spot for Add image and Paste.",
        "",
        "ON AN IMAGE",
        "\u{2022} Drag the image to move it. Hover it to show the buttons at the top right: minimize, maximize and close.",
        "\u{2022} Drag the right edge, bottom edge or the corner to resize. Ctrl + mouse wheel zooms.",
        "\u{2022} Maximize stretches the image over the whole screen; click it again to restore.",
        "\u{2022} Drop another file on the image to replace it.",
        "\u{2022} Right-click for the menu: scale, opacity, rotate / flip, pause, lock, always on top, copy image, show in folder, replace image, dashboard, close and quit.",
        "\u{2022} Keys: Esc closes, Space pauses, Left / Right step one frame, - / + change the speed, Up / Down change the opacity, Ctrl+C copies the image.",
        "\u{2022} Double-click an image to switch between fit-to-screen and 100%. Keys: 0 fits, 1 shows 100%, Ctrl+Shift+C copies the file, Ctrl+Shift+T reopens the window you closed last.",
        "",
        "LOCK WINDOW",
        "\u{2022} A locked image is click-through, so it never gets in the way.",
        "\u{2022} To unlock it, hold Ctrl and click the image.",
        "\u{2022} Ctrl+Alt+L locks or unlocks every window at once, from any app.",
        "",
        "FOUND A PROBLEM?",
        "\u{2022} Use Help > Report a bug to open the issue page on GitHub.",
    ];
    let text = LINES.iter().map(|l| if l.is_empty() { String::new() } else { tr(l) }).collect::<Vec<_>>().join("\n");
    MessageBoxW(hwnd, wide(&text).as_ptr(), wide(&tr("How to use GIF Overlay")).as_ptr(), MB_OK | MB_ICONINFORMATION);
}

unsafe fn clear_history(hwnd: HWND) {
    let q = wide(&tr("Clear the history list?\nThe image files themselves are not deleted."));
    if MessageBoxW(hwnd, q.as_ptr(), wide(&tr("Clear history")).as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
        history_save(&[]);
        refresh_dash();
    }
}

unsafe fn set_sort(hwnd: HWND, wp: WPARAM) {
    let id = wp & 0xFFFF;
    dash().sort = (id - IDM_SORT_RECENT) as u8;
    CheckMenuRadioItem(GetSubMenu(GetMenu(hwnd), 1), IDM_SORT_RECENT as u32, IDM_SORT_LAST as u32, id as u32, MF_BYCOMMAND);
    write_settings(saved_opacity()); // remember the choice
    refresh_dash();
    // a new order starts at the top (every other refresh keeps the scroll position)
    let mut o = POINT { x: 0, y: 0 };
    SendMessageW(dash().list, LVM_GETORIGIN, 0, &mut o as *mut POINT as isize);
    SendMessageW(dash().list, LVM_SCROLL, 0, -o.y as isize);
}

unsafe fn toggle_auto_update(hwnd: HWND) {
    let d = dash();
    d.upd.auto = !d.upd.auto;
    CheckMenuItem(GetMenu(hwnd), IDC_AUTOUPD as u32, MF_BYCOMMAND | if d.upd.auto { MF_CHECKED } else { MF_UNCHECKED });
    write_settings(saved_opacity());
}

unsafe fn toggle_restore(hwnd: HWND) {
    let d = dash();
    d.restore = !d.restore;
    CheckMenuItem(GetMenu(hwnd), IDC_RESTORE as u32, MF_BYCOMMAND | if d.restore { MF_CHECKED } else { MF_UNCHECKED });
    write_settings(saved_opacity()); // remember the choice
    if d.restore {
        save_session(); // the windows open right now are the ones to bring back
    } else {
        let _ = fs::remove_file(exe_file("session.txt")); // no stale session if it is turned on later
    }
}

unsafe fn toggle_autostart(hwnd: HWND) {
    let on = !autostart_on();
    set_autostart(on);
    CheckMenuItem(GetMenu(hwnd), IDC_AUTOSTART as u32, MF_BYCOMMAND | if autostart_on() { MF_CHECKED } else { MF_UNCHECKED });
}

unsafe fn fill_window_menu(wp: WPARAM) {
    let m = wp as HMENU;
    while DeleteMenu(m, 0, MF_BYPOSITION) != 0 {}
    let names: Vec<String> = overlays().iter().take(WIN_MAX).map(|&p| (*p).path.clone()).collect();
    if names.is_empty() {
        AppendMenuW(m, MF_STRING | MF_GRAYED, 0, wide(&tr("No open images")).as_ptr());
    }
    for (i, p) in names.iter().enumerate() {
        let name = Path::new(p).file_name().map_or(p.clone(), |n| n.to_string_lossy().into_owned());
        AppendMenuW(m, MF_STRING, IDC_WIN_BASE + i, wide(&name.replace('&', "&&")).as_ptr()); // && = a literal &
    }
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    let on = if names.is_empty() { MF_GRAYED } else { 0 };
    // the two shortcuts are only shown while they work (Global shortcuts, at the end)
    let keys = |s: String| if dash().hotkeys { s } else { s.split('\t').next().unwrap_or_default().to_string() };
    AppendMenuW(m, MF_STRING | on, IDC_WIN_TOGGLE, wide(&keys(tr("Hide / show all windows	Ctrl+Alt+G"))).as_ptr());
    AppendMenuW(m, MF_STRING | on, IDC_WIN_LOCK, wide(&keys(tr("Lock / unlock all windows\tCtrl+Alt+L"))).as_ptr());
    AppendMenuW(m, MF_STRING | on, IDC_WIN_MIN, wide(&tr("Minimize all")).as_ptr());
    AppendMenuW(m, MF_STRING | on, IDC_WIN_RESTORE, wide(&tr("Restore all")).as_ptr());
    AppendMenuW(m, MF_STRING | on, IDC_WIN_CLOSE, wide(&tr("Close all windows")).as_ptr());
    let reopen = if CLOSED.get().is_empty() { MF_GRAYED } else { 0 };
    AppendMenuW(m, MF_STRING | reopen, IDC_WIN_REOPEN, wide(&tr("Reopen closed window\tCtrl+Shift+T")).as_ptr());
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    let global = if dash().hotkeys { MF_CHECKED } else { 0 };
    AppendMenuW(m, MF_STRING | global, IDC_WIN_HOTKEYS, wide(&tr("Global shortcuts (Ctrl+Alt+G, Ctrl+Alt+L)")).as_ptr());
}

/// Ctrl+Alt+G and Ctrl+Alt+L work from any app, and while they are registered no other app gets
/// them (Photoshop's clipping mask, Reformat Code in JetBrains IDEs...). So they are held only while
/// an image window is open, and not at all once the user turns them off in the Window menu.
pub(crate) fn sync_hotkeys() {
    static HELD: UiCell<bool> = UiCell::new(false);
    let want = dash().hotkeys && !overlays().is_empty();
    if *HELD.get() == want {
        return;
    }
    let hwnd = dash().hwnd;
    unsafe {
        if want {
            // if another app owns one of them, the Window menu items still work
            RegisterHotKey(hwnd, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 0x47); // Ctrl+Alt+G: hide / show every window
            RegisterHotKey(hwnd, 2, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 0x4C); // Ctrl+Alt+L: lock / unlock every window
        } else {
            UnregisterHotKey(hwnd, 1);
            UnregisterHotKey(hwnd, 2);
        }
    }
    *HELD.get() = want;
}

/// Window > Global shortcuts: remember the choice, then take or free the keys.
fn toggle_hotkeys() {
    dash().hotkeys = !dash().hotkeys;
    write_settings(saved_opacity());
    sync_hotkeys();
}

unsafe fn on_list_notify(hwnd: HWND, lp: LPARAM) {
    let nm = &*(lp as *const NMHDR);
    if nm.hwndFrom == dash().list {
        if nm.code == LVN_ITEMACTIVATE {
            // Enter opens every selected thumbnail; a double-click has just selected the one it hit.
            // An unreadable file is dropped from the list once its decode fails.
            let mut paths = selected_paths();
            if paths.is_empty() {
                paths.extend(item_path((*(lp as *const NMITEMACTIVATE)).iItem as usize));
            }
            open_all(&paths);
        } else if nm.code == LVN_KEYDOWN {
            let key = (*(lp as *const NMLVKEYDOWN)).wVKey;
            if key == VK_DELETE {
                remove_items(&selected_paths());
            } else if key == 0x43 && GetAsyncKeyState(VK_CONTROL as i32) < 0 {
                copy_files(hwnd, &selected_paths()); // the files, and their paths as text
            }
        }
    }
}

unsafe fn on_thumb(lp: LPARAM) {
    let (path, thumb) = *Box::from_raw(lp as *mut (String, Option<Thumb>));
    let d = dash();
    let Some(i) = d.items.iter().position(|t| t.path == path) else { return }; // removed meanwhile
    match thumb {
        // only this item's picture changes: rebuilding the whole list for every thumbnail kept the
        // window busy for most of the loading (4.3 s of 4.4 s for 100 photos)
        Some(t) => {
            d.items[i] = t;
            let bmp = thumb_bitmap(d, &d.items[i]);
            let himl = SendMessageW(d.list, LVM_GETIMAGELIST, LVSIL_NORMAL as usize, 0) as HIMAGELIST;
            ImageList_Replace(himl, i as i32, bmp, null_mut());
            DeleteObject(bmp);
            SendMessageW(d.list, LVM_REDRAWITEMS, i, i as isize);
        }
        None => d.items[i].ready = true, // undecodable: keep the blank, do not retry
    }
}

unsafe fn on_copydata(lp: LPARAM) {
    let cds = &*(lp as *const COPYDATASTRUCT);
    if cds.cbData >= 2 {
        let s = slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
        open_gif(String::from_utf16_lossy(s).trim_end_matches('\0'));
    } else {
        show_dash();
    }
}

/// Index into `lang::CODES` for the system's display language.
pub(crate) fn system_language() -> usize {
    lang::detect(unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() })
}

/// Switches the language on the fly: the menu bar is rebuilt, the other texts follow when they next appear.
pub(crate) unsafe fn set_language(hwnd: HWND, pref: Option<usize>) {
    let d = dash();
    d.lang = pref;
    lang::set(pref.unwrap_or_else(system_language));
    let old = GetMenu(hwnd);
    SetMenu(hwnd, null_mut());
    DestroyMenu(old);
    build_menu(hwnd, &MenuState { sort: d.sort, restore: d.restore, lang: pref, auto_update: d.upd.auto, theme: theme::pref() });
    SetWindowTextW(d.empty, wide(&tr(EMPTY_TEXT)).as_ptr());
    write_settings(saved_opacity()); // remember the choice
    refresh_dash(); // "(open)" labels
}

/// What the menu bar shows checked: the View > Sort and Language choices and the two File / Help toggles.
#[derive(Clone, Copy)]
pub(crate) struct MenuState {
    pub(crate) sort: u8,
    pub(crate) restore: bool,
    pub(crate) lang: Option<usize>, // None = follow the system
    pub(crate) auto_update: bool,
    pub(crate) theme: u8, // theme::AUTO / LIGHT / DARK
}

/// Menu bar of the dashboard: File / View / Help. Commands reuse the old button ids.
pub(crate) unsafe fn build_menu(hwnd: HWND, m: &MenuState) {
    let MenuState { sort, restore, lang: pref, auto_update, theme } = *m;
    let bar = CreateMenu();
    let (file, view, help) = (CreatePopupMenu(), CreatePopupMenu(), CreatePopupMenu());
    let add = |m: HMENU, flags: u32, id: usize, text: &str| {
        AppendMenuW(m, flags, id, wide(&tr(text)).as_ptr());
    };
    add(file, MF_STRING, IDC_ADD, "Add image\tCtrl+O");
    add(file, MF_STRING, IDC_PASTE, "Paste image or link\tCtrl+V");
    add(file, MF_SEPARATOR, 0, "");
    add(file, MF_STRING, IDC_CLEAR, "Clear history");
    add(file, MF_STRING | if restore { MF_CHECKED } else { 0 }, IDC_RESTORE, "Reopen windows on start");
    add(file, MF_STRING | if autostart_on() { MF_CHECKED } else { 0 }, IDC_AUTOSTART, "Start with Windows");
    add(file, MF_SEPARATOR, 0, "");
    add(file, MF_STRING, IDC_QUIT_APP, "Quit GIF Overlay");
    add(view, MF_STRING, IDM_SORT_RECENT, "Sort by recently opened");
    add(view, MF_STRING, IDM_SORT_RECENT + SORT_NAME as usize, "Sort by name (A\u{2013}Z)");
    add(view, MF_STRING, IDM_SORT_RECENT + SORT_NAME_DESC as usize, "Sort by name (Z\u{2013}A)");
    add(view, MF_STRING, IDM_SORT_RECENT + SORT_SIZE_DESC as usize, "Sort by size (largest first)");
    add(view, MF_STRING, IDM_SORT_RECENT + SORT_SIZE_ASC as usize, "Sort by size (smallest first)");
    add(view, MF_SEPARATOR, 0, "");
    let langs = CreatePopupMenu();
    add(langs, MF_STRING, IDM_LANG_BASE, "System default");
    for (i, name) in lang::NAMES.iter().enumerate() {
        AppendMenuW(langs, MF_STRING, IDM_LANG_BASE + 1 + i, wide(name).as_ptr()); // each language in its own name
    }
    CheckMenuRadioItem(langs, IDM_LANG_BASE as u32, (IDM_LANG_BASE + lang::NAMES.len()) as u32, (IDM_LANG_BASE + pref.map_or(0, |i| i + 1)) as u32, MF_BYCOMMAND);
    add(view, MF_POPUP, langs as usize, "Language");
    let themes = CreatePopupMenu();
    add(themes, MF_STRING, IDM_THEME_BASE + theme::AUTO as usize, "System default");
    add(themes, MF_STRING, IDM_THEME_BASE + theme::LIGHT as usize, "Light");
    add(themes, MF_STRING, IDM_THEME_BASE + theme::DARK as usize, "Dark");
    CheckMenuRadioItem(themes, IDM_THEME_BASE as u32, IDM_THEME_BASE as u32 + 2, (IDM_THEME_BASE + theme as usize) as u32, MF_BYCOMMAND);
    add(view, MF_POPUP, themes as usize, "Theme");
    add(help, MF_STRING, IDC_HOW_TO, "How to use");
    add(help, MF_STRING, IDC_DEFAULT, "Set as default viewer");
    add(help, MF_SEPARATOR, 0, "");
    add(help, MF_STRING, IDC_BUG, "Report a bug");
    add(help, MF_SEPARATOR, 0, "");
    add(help, MF_STRING, IDC_UPDATE, "Check for updates");
    add(help, MF_STRING | if auto_update { MF_CHECKED } else { 0 }, IDC_AUTOUPD, "Check for updates automatically");
    add(help, MF_STRING | MF_GRAYED, IDC_VERSION, &trf("Version {}", &[VERSION]));
    add(bar, MF_POPUP, file as usize, "File");
    add(bar, MF_POPUP, view as usize, "View");
    add(bar, MF_POPUP, CreatePopupMenu() as usize, "Window"); // filled in by WM_INITMENUPOPUP
    add(bar, MF_POPUP, help as usize, "Help");
    CheckMenuRadioItem(view, IDM_SORT_RECENT as u32, IDM_SORT_LAST as u32, (IDM_SORT_RECENT + sort as usize) as u32, MF_BYCOMMAND);
    SetMenu(hwnd, bar);
}

/// Creates the dashboard window and its native child controls.
pub(crate) unsafe fn create_dash(hinst: HINSTANCE, class: &[u16]) {
    let icc = INITCOMMONCONTROLSEX { dwSize: mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES };
    InitCommonControlsEx(&icc);
    let settings = fs::read_to_string(exe_file("settings.json")).unwrap_or_default();
    // the texts below are created in the saved language (no saved choice: the system's display language)
    let pref = json_val(&settings, "Language").and_then(|v| lang::CODES.iter().position(|c| *c == v.trim_matches('"')));
    lang::set(pref.unwrap_or_else(system_language));
    theme::set_pref(json_val(&settings, "Theme").map_or(theme::AUTO, |v| theme::from_name(&v)));
    theme::apply_app();
    let dpi = GetDpiForSystem();
    let scale = dpi as f32 / 96.0;
    let s = |v: f32| (v * scale) as i32;
    let title = wide("GIF Overlay");
    let hwnd = CreateWindowExW(
        0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT, CW_USEDEFAULT, s(960.0), s(560.0),
        null_mut(), null_mut(), hinst, null(),
    );
    // back where it was last time, before it is ever shown (Windows moves it onto a screen if that one is gone)
    let place = json_val(&settings, "DashWindow").and_then(|v| DashPlace::parse(&v));
    if let Some(p) = place {
        let mut wp: WINDOWPLACEMENT = mem::zeroed();
        wp.length = mem::size_of::<WINDOWPLACEMENT>() as u32;
        wp.showCmd = SW_HIDE as u32;
        wp.rcNormalPosition = RECT { left: p.rect[0], top: p.rect[1], right: p.rect[2], bottom: p.rect[3] };
        SetWindowPlacement(hwnd, &wp);
    }
    // a shortcut's "Run" choice wins over what was saved
    let start_max = match startup_show_cmd() {
        Some(c) if c == SW_SHOWMAXIMIZED as u16 => true,
        Some(c) if c == SW_SHOWNORMAL as u16 || c == SW_SHOWDEFAULT as u16 => place.is_some_and(|p| p.max),
        Some(_) => false,
        None => place.is_some_and(|p| p.max),
    };
    let child = |class: &str, text: &str, style: u32, id: usize| {
        CreateWindowExW(0, wide(class).as_ptr(), wide(text).as_ptr(), WS_CHILD | style, 0, 0, 0, 0, hwnd, id as HMENU, hinst, null())
    };
    let list = child(
        "SysListView32", "",
        WS_VISIBLE | WS_TABSTOP | LVS_ICON | LVS_AUTOARRANGE | LVS_SHOWSELALWAYS,
        IDC_LIST,
    );
    let empty = child("STATIC", &tr(EMPTY_TEXT), 0x1 /* SS_CENTER */, 0);

    // Explorer-style selection and system UI font, like any native app
    SetWindowTheme(list, wide("Explorer").as_ptr(), null());
    SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, LVS_EX_DOUBLEBUFFER as isize);
    let mut ncm: NONCLIENTMETRICSW = mem::zeroed();
    ncm.cbSize = mem::size_of::<NONCLIENTMETRICSW>() as u32;
    SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, ncm.cbSize, &mut ncm as *mut _ as *mut c_void, 0, dpi);
    let font = CreateFontIndirectW(&ncm.lfMessageFont);
    for c in [list, empty] {
        SendMessageW(c, WM_SETFONT, font as usize, 1);
    }
    let sort = json_val(&fs::read_to_string(exe_file("settings.json")).unwrap_or_default(), "DashSort")
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|&v| v <= SORT_SIZE_ASC)
        .unwrap_or(SORT_RECENT);
    let restore = json_val(&settings, "RestoreSession").is_none_or(|v| v != "false"); // on unless turned off
    let upd = UpdatePrefs {
        auto: json_val(&settings, "AutoUpdate").is_none_or(|v| v != "false"),
        last_check: json_val(&settings, "LastUpdateCheck").and_then(|v| v.parse().ok()).unwrap_or(0),
        notified: json_val(&settings, "UpdateNotified").map(|v| v.trim_matches('"').to_string()).unwrap_or_default(),
    };
    let hotkeys = json_val(&settings, "GlobalHotkeys").is_none_or(|v| v != "false"); // on unless turned off
    build_menu(hwnd, &MenuState { sort, restore, lang: pref, auto_update: upd.auto, theme: theme::pref() });

    let (tw, th) = (s(144.0) as usize, s(112.0) as usize);
    SendMessageW(list, LVM_SETICONSPACING, 0, ((th as isize + s(60.0) as isize) << 16) | (tw as isize + s(28.0) as isize));
    *dash() = Dash { hwnd, list, sort, restore, lang: pref, upd, hotkeys, empty, scale, tw, th, items: Vec::new(), loading: Vec::new(), place, start_max };
    apply_dash_theme();
    DragAcceptFiles(hwnd, 1);
    // Ctrl+Alt+G / Ctrl+Alt+L are registered when the first image window opens (sync_hotkeys)
    layout();
}


/// How the shortcut or the program that started the app asks it to show (STARTUPINFO), if it says.
unsafe fn startup_show_cmd() -> Option<u16> {
    let mut si: STARTUPINFOW = mem::zeroed();
    si.cb = mem::size_of::<STARTUPINFOW>() as u32;
    GetStartupInfoW(&mut si);
    (si.dwFlags & STARTF_USESHOWWINDOW != 0).then_some(si.wShowWindow)
}

/// A shortcut set to "Run: Minimized" started the app.
pub(crate) fn starts_minimized() -> bool {
    let min = [SW_SHOWMINIMIZED, SW_MINIMIZE, SW_SHOWMINNOACTIVE];
    unsafe { startup_show_cmd() }.is_some_and(|c| min.iter().any(|&m| m as u16 == c))
}

/// Remembers where the dashboard is (settings.json) while it is on screen; a hidden one keeps what was saved.
pub(crate) unsafe fn remember_dash_place() {
    let d = dash();
    if d.hwnd.is_null() || IsWindowVisible(d.hwnd) == 0 {
        return;
    }
    let mut wp: WINDOWPLACEMENT = mem::zeroed();
    wp.length = mem::size_of::<WINDOWPLACEMENT>() as u32;
    if GetWindowPlacement(d.hwnd, &mut wp) == 0 {
        return;
    }
    let r = wp.rcNormalPosition;
    // minimized counts as what it goes back to: maximized only if it was maximized before
    let max = wp.showCmd == SW_SHOWMAXIMIZED as u32 || (wp.showCmd == SW_SHOWMINIMIZED as u32 && wp.flags & WPF_RESTORETOMAXIMIZED != 0);
    let place = Some(DashPlace { rect: [r.left, r.top, r.right, r.bottom], max });
    if place != d.place {
        d.place = place;
        write_settings(saved_opacity());
    }
}

/// Colors and themed parts of the dashboard window for the current theme (not the thumbnails).
unsafe fn apply_dash_theme() {
    let d = dash();
    theme::apply_titlebar(d.hwnd);
    SetWindowTheme(d.list, wide(if theme::dark() { "DarkMode_Explorer" } else { "Explorer" }).as_ptr(), null());
    SendMessageW(d.list, LVM_SETBKCOLOR, 0, theme::window_bg() as isize);
    SendMessageW(d.list, LVM_SETTEXTBKCOLOR, 0, theme::window_bg() as isize);
    SendMessageW(d.list, LVM_SETTEXTCOLOR, 0, theme::text() as isize);
    DrawMenuBar(d.hwnd);
    InvalidateRect(d.hwnd, null(), 1);
    InvalidateRect(d.list, null(), 1);
}

/// Applies the theme after it changed (menu choice, or Windows switched while following it).
unsafe fn reapply_theme(hwnd: HWND) {
    theme::apply_app();
    apply_dash_theme();
    let d = dash();
    let old = GetMenu(hwnd);
    SetMenu(hwnd, null_mut());
    DestroyMenu(old);
    build_menu(hwnd, &MenuState { sort: d.sort, restore: d.restore, lang: d.lang, auto_update: d.upd.auto, theme: theme::pref() });
    d.items.clear(); // the thumbnails are blended onto the background color: build them again
    refresh_dash();
}

/// View > Theme: remember the choice and apply it.
unsafe fn set_theme(hwnd: HWND, choice: u8) {
    theme::set_pref(choice);
    write_settings(saved_opacity());
    reapply_theme(hwnd);
}

/// WM_SETTINGCHANGE that says the user switched Windows between light and dark.
unsafe fn is_color_change(lp: LPARAM) -> bool {
    if lp == 0 {
        return false;
    }
    let p = lp as *const u16;
    let s: Vec<u16> = (0..32).map(|i| *p.add(i)).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&s) == "ImmersiveColorSet"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dash_place_round_trips_and_rejects_junk() {
        for p in [DashPlace { rect: [-1800, 40, -600, 700], max: false }, DashPlace { rect: [10, 20, 970, 580], max: true }] {
            assert_eq!(DashPlace::parse(&p.to_setting()), Some(p));
        }
        assert_eq!(DashPlace::parse("\"10,20,970,580,0\"").map(|p| p.rect), Some([10, 20, 970, 580]));
        for bad in ["", "1,2,3", "10,20,970,580,2", "0,0,50,50,0", "a,b,c,d,0", "10,20,970,580,0,1"] {
            assert_eq!(DashPlace::parse(bad), None, "{bad}");
        }
    }
}
