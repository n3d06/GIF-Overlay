//! Small helpers shared by every module (wide strings, paths, atomic writes).

use crate::*;

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub(crate) fn exe_file(name: &str) -> PathBuf {
    let mut p = std::env::current_exe().unwrap_or_default();
    p.set_file_name(name);
    p
}

/// Writes next to the exe via a temp file + rename, so a crash mid-write cannot leave a half file.
pub(crate) fn write_atomic(name: &str, data: &[u8]) {
    let tmp = exe_file(&format!("{name}.tmp"));
    if fs::write(&tmp, data).and_then(|_| fs::rename(&tmp, exe_file(name))).is_err() {
        let _ = fs::remove_file(&tmp);
        // a read-only folder (the portable zip in Program Files) would lose every setting without a word; say it once
        static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            show_error(&tr("Cannot save settings or history next to the app. Move the app to a folder you can write to."));
        }
    }
}

pub(crate) fn abs_path(p: &str) -> String {
    std::path::absolute(p).map_or(p.to_string(), |p| p.to_string_lossy().into_owned())
}


/// State that only the UI thread touches: every window procedure runs there, and the worker
/// threads only post messages (they never read these globals). It replaces `static mut`, keeps the
/// one `unsafe` in a single place, and panics if a second thread ever calls `get`.
pub(crate) struct UiCell<T> {
    value: std::cell::UnsafeCell<T>,
    owner: std::sync::OnceLock<std::thread::ThreadId>,
}

unsafe impl<T> Sync for UiCell<T> {}

impl<T> UiCell<T> {
    pub(crate) const fn new(value: T) -> Self {
        UiCell { value: std::cell::UnsafeCell::new(value), owner: std::sync::OnceLock::new() }
    }

    pub(crate) fn get(&'static self) -> UiRef<T> {
        let id = *self.owner.get_or_init(|| std::thread::current().id());
        assert_eq!(id, std::thread::current().id(), "UI-only state used from another thread");
        UiRef(self.value.get())
    }
}

/// A handle to UI state that borrows it only for the expression using it, so keeping one across a
/// call that re-enters a window procedure (which fetches the state again) never makes two `&mut`.
/// A reference taken from it must not be kept across such a call.
pub(crate) struct UiRef<T: 'static>(*mut T);

impl<T> Clone for UiRef<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for UiRef<T> {}

impl<T> std::ops::Deref for UiRef<T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.0 }
    }
}

impl<T> std::ops::DerefMut for UiRef<T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.0 }
    }
}

impl<T> UiRef<T> {
    /// # Safety
    /// `p` stays valid, and UI-thread only, while any copy of the handle is used.
    pub(crate) unsafe fn from_ptr(p: *mut T) -> Self {
        UiRef(p)
    }

    pub(crate) fn as_ptr(self) -> *mut T {
        self.0
    }

    pub(crate) fn map<U>(self, f: impl FnOnce(&mut T) -> &mut U) -> UiRef<U> {
        UiRef(f(unsafe { &mut *self.0 }))
    }
}
