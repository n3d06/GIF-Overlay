//! The dashboard window: history list, menu bar and window procedure.

use crate::*;

pub(crate) const ISSUES_URL: &str = "https://github.com/n3d06/GIF-Overlay/issues";

pub(crate) const EMPTY_TEXT: &str = "No history yet\r\nUse File > Open or drop an image here.";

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
    pub(crate) place: Option<DashPlace>,
    pub(crate) start_max: bool,
    pub(crate) zoom: usize,
    pub(crate) wheel: i32,
    pub(crate) hover: Hover,
}

#[derive(Default)]
pub(crate) struct Hover {
    pub(crate) path: Option<String>,
    pub(crate) playing: bool,
    pub(crate) frame: usize,
    pub(crate) previews: Vec<Preview>,
    pub(crate) pending: Vec<String>,
}

pub(crate) const THUMB_SIZES: [(f32, f32); 5] = [(96.0, 75.0), (120.0, 93.0), (144.0, 112.0), (192.0, 149.0), (256.0, 199.0)];

pub(crate) const ZOOM_DEFAULT: usize = 2;

const T_HOVER: usize = 1;

const T_PLAY: usize = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct DashPlace {
    pub(crate) rect: [i32; 4], // left, top, right, bottom
    pub(crate) max: bool,
}

impl DashPlace {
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

pub(crate) fn dash() -> UiRef<Dash> {
    DASH.get().map(|d| d.as_mut().expect("dashboard not created"))
}

pub(crate) fn refresh_dash() {
    let mut d = dash();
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
            None => cached_thumb(&p, d.tw, d.th).or_else(|| {
                let t = placeholder_thumb(&p, d.tw, d.th)?;
                missing.push(p);
                Some(t)
            }),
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
            let bmp = thumb_bitmap(&d, t);
            ImageList_Add(himl, bmp, null_mut());
            DeleteObject(bmp);
        }
        let prev = SendMessageW(d.list, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, himl as isize);
        if prev != 0 {
            ImageList_Destroy(prev as HIMAGELIST);
        }
        // inserting re-enters dash_proc: hold nothing borrowed from `d`
        let rows: Vec<(String, bool)> = d
            .items
            .iter()
            .map(|t| {
                let label = if is_open(&t.path) { trf("{} (open)", &[&t.name]) } else { t.name.clone() };
                (label, keep_selected.contains(&t.path))
            })
            .collect();
        for (i, (label, selected)) in rows.into_iter().enumerate() {
            let mut name = wide(&label);
            let mut it: LVITEMW = mem::zeroed();
            it.mask = LVIF_TEXT | LVIF_IMAGE;
            it.iItem = i as i32;
            it.iImage = i as i32;
            it.pszText = name.as_mut_ptr();
            SendMessageW(d.list, LVM_INSERTITEMW, 0, &it as *const _ as isize);
            if selected {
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
    item_bitmap(d, &t.px, &t.path)
}

unsafe fn item_bitmap(d: &Dash, px: &[u32], path: &str) -> HBITMAP {
    let mut px = px.to_vec(); // the dot is drawn on a copy so the cached thumbnail stays clean
    if is_open(path) {
        draw_open_badge(&mut px, d.tw, d.scale);
    }
    CreateBitmap(d.tw as i32, d.th as i32, 1, 32, px.as_ptr() as *const c_void)
}

unsafe fn set_item_image(i: usize, px: &[u32]) {
    let d = dash();
    let bmp = item_bitmap(&d, px, &d.items[i].path);
    let himl = SendMessageW(d.list, LVM_GETIMAGELIST, LVSIL_NORMAL as usize, 0) as HIMAGELIST;
    ImageList_Replace(himl, i as i32, bmp, null_mut());
    DeleteObject(bmp);
    SendMessageW(d.list, LVM_REDRAWITEMS, i, i as isize);
}

unsafe fn item_at(pt: POINT) -> Option<String> {
    let mut hit: LVHITTESTINFO = mem::zeroed();
    hit.pt = pt;
    SendMessageW(dash().list, LVM_HITTEST, 0, &mut hit as *mut LVHITTESTINFO as isize);
    if hit.iItem >= 0 && hit.flags & (LVHT_ONITEMICON | LVHT_ONITEMLABEL) != 0 { item_path(hit.iItem as usize) } else { None }
}

unsafe fn item_under_cursor() -> Option<String> {
    let d = dash();
    if IsWindowVisible(d.hwnd) == 0 || IsIconic(d.hwnd) != 0 {
        return None;
    }
    let mut pt: POINT = mem::zeroed();
    let mut r: RECT = mem::zeroed();
    GetCursorPos(&mut pt);
    ScreenToClient(d.list, &mut pt);
    GetClientRect(d.list, &mut r);
    if pt.x < r.left || pt.y < r.top || pt.x >= r.right || pt.y >= r.bottom {
        return None;
    }
    item_at(pt)
}

pub(crate) unsafe fn hover_move(lp: LPARAM) {
    let path = item_at(POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 });
    if path != dash().hover.path {
        stop_preview();
        let mut d = dash();
        if path.is_some() {
            SetTimer(d.hwnd, T_HOVER, 250, None);
        }
        d.hover.path = path;
    }
}

unsafe fn stop_preview() {
    let mut d = dash();
    KillTimer(d.hwnd, T_HOVER);
    KillTimer(d.hwnd, T_PLAY);
    let path = d.hover.path.take();
    if mem::take(&mut d.hover.playing) {
        if let Some(i) = path.and_then(|p| d.items.iter().position(|t| t.path == p)) {
            set_item_image(i, &d.items[i].px.clone());
        }
    }
}

unsafe fn drop_previews() {
    stop_preview();
    dash().hover.previews.clear();
}

unsafe fn on_hover_timer() {
    let mut d = dash();
    KillTimer(d.hwnd, T_HOVER);
    let Some(path) = d.hover.path.clone() else { return };
    if item_under_cursor().as_ref() != Some(&path) {
        stop_preview();
        return;
    }
    if !d.items.iter().any(|t| t.path == path && t.anim.0 > 1) {
        return;
    }
    if let Some(k) = d.hover.previews.iter().position(|p| p.path == path) {
        let p = d.hover.previews.remove(k);
        d.hover.previews.insert(0, p);
        start_play();
    } else if !d.hover.pending.contains(&path) {
        d.hover.pending.push(path.clone());
        spawn_preview(path);
    }
}

unsafe fn on_preview(lp: LPARAM) {
    const BUDGET: usize = 96 << 20;
    let (path, preview) = *Box::from_raw(lp as *mut (String, Option<Preview>));
    let mut d = dash();
    d.hover.pending.retain(|p| *p != path);
    let Some(p) = preview.filter(|p| p.frames.len() > 1 && p.frames[0].len() == d.tw * d.th) else { return };
    let frame_bytes = d.tw * d.th * 4;
    d.hover.previews.insert(0, p);
    let mut total = 0;
    d.hover.previews.retain(|p| {
        total += p.frames.len() * frame_bytes;
        total <= BUDGET
    });
    if d.hover.path.as_ref() == Some(&path) && !d.hover.playing {
        start_play();
    }
}

unsafe fn start_play() {
    let mut d = dash();
    d.hover.playing = true;
    d.hover.frame = 0;
    show_frame();
}

unsafe fn show_frame() {
    let d = dash();
    let Some(path) = d.hover.path.clone() else { return };
    let (Some(i), Some(p)) = (d.items.iter().position(|t| t.path == path), d.hover.previews.iter().find(|p| p.path == path)) else {
        stop_preview();
        return;
    };
    let f = d.hover.frame % p.frames.len();
    let (px, delay) = (p.frames[f].clone(), p.delays[f]);
    set_item_image(i, &px);
    SetTimer(d.hwnd, T_PLAY, delay.max(20), None);
}

unsafe fn on_play_timer() {
    let mut d = dash();
    if item_under_cursor() != d.hover.path {
        stop_preview();
        return;
    }
    d.hover.frame += 1;
    show_frame();
}

unsafe fn apply_thumb_size() {
    let mut d = dash();
    let (w, h) = THUMB_SIZES[d.zoom];
    let scale = d.scale;
    let s = |v: f32| (v * scale) as i32;
    (d.tw, d.th) = (s(w) as usize, s(h) as usize);
    SendMessageW(d.list, LVM_SETICONSPACING, 0, ((d.th as isize + s(60.0) as isize) << 16) | (d.tw as isize + s(28.0) as isize));
}

pub(crate) unsafe fn dash_wheel(delta: i16) {
    let mut d = dash();
    d.wheel += delta as i32;
    let steps = d.wheel / 120;
    if steps != 0 {
        d.wheel -= steps * 120;
        set_zoom((d.zoom as i32 + steps).clamp(0, THUMB_SIZES.len() as i32 - 1) as usize);
    }
}

unsafe fn set_zoom(zoom: usize) {
    let mut d = dash();
    if zoom == d.zoom {
        return;
    }
    let anchor = item_under_cursor().or_else(|| selected().and_then(item_path));
    drop_previews();
    cancel_thumbs();
    let (ow, oh) = (d.tw, d.th);
    d.zoom = zoom;
    apply_thumb_size();
    let (tw, th) = (d.tw, d.th);
    for t in &mut d.items {
        match cached_thumb(&t.path, tw, th) {
            Some(c) => *t = c,
            None => {
                t.px = rescale(&t.px, ow, oh, tw, th);
                t.ready = false;
            }
        }
    }
    refresh_dash();
    spawn_thumbs(d.items.iter().filter(|t| !t.ready).map(|t| t.path.clone()).collect());
    if let Some(i) = anchor.and_then(|p| d.items.iter().position(|t| t.path == p)) {
        SendMessageW(d.list, LVM_ENSUREVISIBLE, i, 0);
    }
    write_settings(saved_opacity());
}

pub(crate) fn file_size_text(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1 << 20 => format!("{:.0} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
    }
}

pub(crate) fn info_tip(t: &Thumb) -> String {
    let mut facts = Vec::new();
    if t.dims.0 > 0 {
        facts.push(format!("{} × {} px", t.dims.0, t.dims.1));
    }
    if t.anim.0 > 1 {
        facts.push(trf("{} frames", &[&t.anim.0.to_string()]));
        facts.push(format!("{:.1} s", t.anim.1 as f64 / 1000.0));
    }
    facts.push(file_size_text(t.size));
    format!("{}\r\n{}\r\n{}", t.name, facts.join(" · "), t.path)
}

/// Is this file shown in an image window right now?
fn is_open(path: &str) -> bool {
    overlays().iter().any(|&p| unsafe { (*p).path.eq_ignore_ascii_case(path) })
}

pub(crate) fn show_dash() {
    refresh_dash();
    unsafe {
        let mut d = dash();
        if mem::take(&mut d.start_max) {
            ShowWindow(d.hwnd, SW_SHOWMAXIMIZED);
        } else {
            ShowWindow(d.hwnd, SW_SHOW);
            if IsIconic(d.hwnd) != 0 {
                ShowWindow(d.hwnd, SW_RESTORE);
            }
        }
        SetForegroundWindow(d.hwnd);
        SetFocus(d.list);
    }
}

pub(crate) fn show_dash_minimized() {
    refresh_dash();
    unsafe {
        let mut d = dash();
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
            add(MF_STRING, IDM_ADD, "Open\tCtrl+O");
            add(MF_STRING, IDM_PASTE, "Paste\tCtrl+V");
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
        WM_UPDATE_READY => {
            finish_update(hwnd, *Box::from_raw(lp as *mut Result<PathBuf, String>));
            0
        }
        // the Window menu (3rd of the bar) lists the open images each time it opens
        WM_INITMENUPOPUP if lp & 0xFFFF == 2 && (lp >> 16) & 0xFFFF == 0 => {
            fill_window_menu(wp);
            0
        }
        WM_COMMAND if (IDC_WIN_BASE..IDC_WIN_BASE + WIN_MAX).contains(&(wp & 0xFFFF)) => {
            if let Some(&p) = overlays().get((wp & 0xFFFF) - IDC_WIN_BASE) {
                show_overlay(UiRef::from_ptr(p));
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
            for p in overlays().to_vec() {
                minimize(UiRef::from_ptr(p));
            }
            0
        }
        WM_COMMAND if wp & 0xFFFF == IDC_WIN_RESTORE => {
            for p in overlays().to_vec() {
                let a = UiRef::from_ptr(p);
                if a.locked {
                    ShowWindow(a.hwnd, SW_SHOWNOACTIVATE); // activating it would unlock it
                } else {
                    show_overlay(a);
                }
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
        WM_PREVIEW => {
            on_preview(lp);
            0
        }
        WM_TIMER if wp == T_HOVER => {
            on_hover_timer();
            0
        }
        WM_TIMER if wp == T_PLAY => {
            on_play_timer();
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
            remember_dash_place(); // no WM_CLOSE on sign-out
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
    const LINES: [&str; 24] = [
        "OPEN AN IMAGE",
        "\u{2022} Use File > Open, drop a file here, or double-click a thumbnail.",
        "\u{2022} Rest the mouse on a thumbnail to play it and see its details. Ctrl + mouse wheel changes the thumbnail size.",
        "\u{2022} Ctrl+V pastes a screenshot, a copied file, or an image link (http / https).",
        "\u{2022} Right-click a thumbnail: Open, Show in folder, Copy file (Ctrl+C), Copy path, Remove (Delete).",
        "\u{2022} Ctrl+click or Shift+click selects several thumbnails (Ctrl+A selects all). Enter opens them, Delete removes them, Ctrl+C copies the files.",
        "\u{2022} Right-click an empty spot for Open and Paste.",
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
        "\u{2022} To unlock it, switch to its window with Alt+Tab.",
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
    let mut d = dash();
    d.upd.auto = !d.upd.auto;
    CheckMenuItem(GetMenu(hwnd), IDC_AUTOUPD as u32, MF_BYCOMMAND | if d.upd.auto { MF_CHECKED } else { MF_UNCHECKED });
    write_settings(saved_opacity());
}

unsafe fn toggle_restore(hwnd: HWND) {
    let mut d = dash();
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
    AppendMenuW(m, MF_STRING | on, IDC_WIN_TOGGLE, wide(&keys(tr("Hide / show all\tCtrl+Alt+G"))).as_ptr());
    AppendMenuW(m, MF_STRING | on, IDC_WIN_LOCK, wide(&keys(tr("Lock / unlock all\tCtrl+Alt+L"))).as_ptr());
    AppendMenuW(m, MF_STRING | on, IDC_WIN_MIN, wide(&tr("Minimize all")).as_ptr());
    AppendMenuW(m, MF_STRING | on, IDC_WIN_RESTORE, wide(&tr("Restore all")).as_ptr());
    AppendMenuW(m, MF_STRING | on, IDC_WIN_CLOSE, wide(&tr("Close all")).as_ptr());
    let reopen = if CLOSED.get().is_empty() { MF_GRAYED } else { 0 };
    AppendMenuW(m, MF_STRING | reopen, IDC_WIN_REOPEN, wide(&tr("Reopen closed\tCtrl+Shift+T")).as_ptr());
    AppendMenuW(m, MF_SEPARATOR, 0, null());
    let global = if dash().hotkeys { MF_CHECKED } else { 0 };
    AppendMenuW(m, MF_STRING | global, IDC_WIN_HOTKEYS, wide(&tr("Global shortcuts")).as_ptr());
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
        } else if nm.code == LVN_GETINFOTIPW {
            let tip = &mut *(lp as *mut NMLVGETINFOTIPW);
            if let Some(t) = dash().items.get(tip.iItem as usize).filter(|_| tip.cchTextMax > 0) {
                let text: Vec<u16> = info_tip(t).encode_utf16().take(tip.cchTextMax as usize - 1).chain([0]).collect();
                std::ptr::copy_nonoverlapping(text.as_ptr(), tip.pszText, text.len());
            }
        }
    }
}

unsafe fn on_thumb(lp: LPARAM) {
    let (path, thumb) = *Box::from_raw(lp as *mut (String, Option<Thumb>));
    let mut d = dash();
    let Some(i) = d.items.iter().position(|t| t.path == path) else { return }; // removed meanwhile
    match thumb {
        Some(t) if t.px.len() != d.tw * d.th => {} // built before a size change
        // only this item's picture changes: rebuilding the whole list for every thumbnail kept the
        // window busy for most of the loading (4.3 s of 4.4 s for 100 photos)
        Some(t) => {
            d.items[i] = t;
            set_item_image(i, &d.items[i].px.clone());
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
    let mut d = dash();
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
    add(file, MF_STRING, IDC_ADD, "Open\tCtrl+O");
    add(file, MF_STRING, IDC_PASTE, "Paste\tCtrl+V");
    add(file, MF_SEPARATOR, 0, "");
    add(file, MF_STRING, IDC_CLEAR, "Clear history");
    add(file, MF_STRING | if restore { MF_CHECKED } else { 0 }, IDC_RESTORE, "Reopen on start");
    add(file, MF_STRING | if autostart_on() { MF_CHECKED } else { 0 }, IDC_AUTOSTART, "Start with Windows");
    add(file, MF_SEPARATOR, 0, "");
    add(file, MF_STRING, IDC_QUIT_APP, "Quit");
    add(view, MF_STRING, IDM_SORT_RECENT, "Recently opened");
    add(view, MF_STRING, IDM_SORT_RECENT + SORT_NAME as usize, "Name A\u{2013}Z");
    add(view, MF_STRING, IDM_SORT_RECENT + SORT_NAME_DESC as usize, "Name Z\u{2013}A");
    add(view, MF_STRING, IDM_SORT_RECENT + SORT_SIZE_DESC as usize, "Largest first");
    add(view, MF_STRING, IDM_SORT_RECENT + SORT_SIZE_ASC as usize, "Smallest first");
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
    add(help, MF_STRING, IDC_DEFAULT, "Set as default");
    add(help, MF_SEPARATOR, 0, "");
    add(help, MF_STRING, IDC_BUG, "Report a bug");
    add(help, MF_SEPARATOR, 0, "");
    add(help, MF_STRING, IDC_UPDATE, "Check for updates");
    add(help, MF_STRING | if auto_update { MF_CHECKED } else { 0 }, IDC_AUTOUPD, "Check automatically");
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
    let place = json_val(&settings, "DashWindow").and_then(|v| DashPlace::parse(&v));
    if let Some(p) = place {
        let mut wp: WINDOWPLACEMENT = mem::zeroed();
        wp.length = mem::size_of::<WINDOWPLACEMENT>() as u32;
        wp.showCmd = SW_HIDE as u32;
        wp.rcNormalPosition = RECT { left: p.rect[0], top: p.rect[1], right: p.rect[2], bottom: p.rect[3] };
        SetWindowPlacement(hwnd, &wp);
    }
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
    SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_DOUBLEBUFFER | LVS_EX_INFOTIP) as isize);
    let tips = SendMessageW(list, LVM_GETTOOLTIPS, 0, 0) as HWND;
    SendMessageW(tips, TTM_SETMAXTIPWIDTH, 0, s(480.0) as isize);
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

    let zoom = json_val(&settings, "ThumbSize")
        .and_then(|v| v.parse::<f32>().ok())
        .and_then(|w| THUMB_SIZES.iter().position(|s| s.0 == w))
        .unwrap_or(ZOOM_DEFAULT);
    *dash() = Dash {
        hwnd, list, sort, restore, lang: pref, upd, hotkeys, empty, scale, tw: 0, th: 0, items: Vec::new(), loading: Vec::new(),
        place, start_max, zoom, wheel: 0, hover: Hover::default(),
    };
    apply_thumb_size();
    apply_dash_theme();
    prune_thumb_cache();
    DragAcceptFiles(hwnd, 1);
    // Ctrl+Alt+G / Ctrl+Alt+L are registered when the first image window opens (sync_hotkeys)
    layout();
}


unsafe fn startup_show_cmd() -> Option<u16> {
    let mut si: STARTUPINFOW = mem::zeroed();
    si.cb = mem::size_of::<STARTUPINFOW>() as u32;
    GetStartupInfoW(&mut si);
    (si.dwFlags & STARTF_USESHOWWINDOW != 0).then_some(si.wShowWindow)
}

pub(crate) fn starts_minimized() -> bool {
    let min = [SW_SHOWMINIMIZED, SW_MINIMIZE, SW_SHOWMINNOACTIVE];
    unsafe { startup_show_cmd() }.is_some_and(|c| min.iter().any(|&m| m as u16 == c))
}

pub(crate) unsafe fn remember_dash_place() {
    let mut d = dash();
    if d.hwnd.is_null() || IsWindowVisible(d.hwnd) == 0 {
        return;
    }
    let mut wp: WINDOWPLACEMENT = mem::zeroed();
    wp.length = mem::size_of::<WINDOWPLACEMENT>() as u32;
    if GetWindowPlacement(d.hwnd, &mut wp) == 0 {
        return;
    }
    let r = wp.rcNormalPosition;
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
    let tips = SendMessageW(d.list, LVM_GETTOOLTIPS, 0, 0) as HWND;
    SetWindowTheme(tips, wide(if theme::dark() { "DarkMode_Explorer" } else { "Explorer" }).as_ptr(), null());
    DrawMenuBar(d.hwnd);
    InvalidateRect(d.hwnd, null(), 1);
    InvalidateRect(d.list, null(), 1);
}

/// Applies the theme after it changed (menu choice, or Windows switched while following it).
unsafe fn reapply_theme(hwnd: HWND) {
    theme::apply_app();
    apply_dash_theme();
    let mut d = dash();
    let old = GetMenu(hwnd);
    SetMenu(hwnd, null_mut());
    DestroyMenu(old);
    build_menu(hwnd, &MenuState { sort: d.sort, restore: d.restore, lang: d.lang, auto_update: d.upd.auto, theme: theme::pref() });
    drop_previews();
    cancel_thumbs();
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

    #[test]
    fn info_tip_lines() {
        assert_eq!((file_size_text(900), file_size_text(5 * 1024), file_size_text(3 << 20)), ("900 B".into(), "5 KB".into(), "3.0 MB".into()));
        let t = Thumb { path: r"C:\a\b.png".into(), name: "b.png".into(), size: 2048, ready: true, px: Vec::new(), dims: (640, 480), anim: (1, 0) };
        assert_eq!(info_tip(&t), "b.png\r\n640 × 480 px · 2 KB\r\nC:\\a\\b.png");
    }
}
