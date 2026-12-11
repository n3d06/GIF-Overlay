//! Dashboard thumbnails.

use crate::*;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) struct Thumb {
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) size: u64, // file size in bytes
    pub(crate) ready: bool, // false while the thumbnail is still being built on a worker thread (px is a blank)
    pub(crate) px: Vec<u32>, // opaque BGRA, tw*th
    pub(crate) dims: (usize, usize),
    pub(crate) anim: (usize, u32), // frames, total ms
}

pub(crate) struct Preview {
    pub(crate) path: String,
    pub(crate) frames: Vec<Vec<u32>>,
    pub(crate) delays: Vec<u32>,
}

/// Mean of the source pixels in [x0,x1) x [y0,y1) (premultiplied, so averaging is correct).
pub(crate) fn box_avg(f: &[u32], gw: usize, gh: usize, x0: f32, y0: f32, x1: f32, y1: f32) -> u32 {
    let (xs, ys) = ((x0 as usize).min(gw - 1), (y0 as usize).min(gh - 1));
    let (xe, ye) = ((x1.ceil() as usize).clamp(xs + 1, gw), (y1.ceil() as usize).clamp(ys + 1, gh));
    let (mut acc, mut n) = ([0u32; 4], 0u32);
    for y in ys..ye {
        for x in xs..xe {
            for (i, c) in acc.iter_mut().enumerate() {
                *c += (f[y * gw + x] >> (i * 8)) & 0xFF;
            }
            n += 1;
        }
    }
    acc.iter().enumerate().fold(0, |o, (i, c)| o | ((c + n / 2) / n) << (i * 8))
}

/// Blended onto the list background so transparent GIFs look right.
pub(crate) fn fit(frame: &[u32], gw: usize, gh: usize, tw: usize, th: usize) -> Vec<u32> {
    let s = (tw as f32 / gw as f32).min(th as f32 / gh as f32).min(2.0);
    let (dw, dh) = (((gw as f32 * s) as usize).clamp(1, tw), ((gh as f32 * s) as usize).clamp(1, th));
    let (ox, oy) = ((tw - dw) / 2, (th - dh) / 2);
    let bg = pixel(window_bg()) & 0x00FF_FFFF;
    let mut px = vec![0xFF00_0000 | bg; tw * th];
    for y in 0..dh {
        for x in 0..dw {
            // averaging the covered source area avoids the jagged edges bilinear gives when shrinking
            let p = if s < 1.0 {
                box_avg(frame, gw, gh, x as f32 / s, y as f32 / s, (x + 1) as f32 / s, (y + 1) as f32 / s)
            } else {
                sample(frame, gw, gh, (x as f32 + 0.5) / s - 0.5, (y as f32 + 0.5) / s - 0.5)
            };
            let a = p >> 24;
            let mut o = 0xFF00_0000;
            for sh in [0, 8, 16] {
                o |= (((p >> sh) & 0xFF) + ((bg >> sh) & 0xFF) * (255 - a) / 255).min(255) << sh;
            }
            px[(oy + y) * tw + ox + x] = o;
        }
    }
    px
}

pub(crate) fn make_thumb(path: &str, tw: usize, th: usize) -> Option<Thumb> {
    if let Some(t) = cached_thumb(path, tw, th) {
        return Some(t);
    }
    let (fw, fh, frame, gw, gh) = crate::decode::decode_thumb(path, tw, th).ok()?;
    let t = Thumb {
        path: path.to_string(),
        name: Path::new(path).file_name()?.to_string_lossy().into_owned(),
        size: fs::metadata(path).map_or(0, |m| m.len()),
        ready: true,
        px: fit(&frame, fw, fh, tw, th),
        dims: (gw, gh),
        anim: crate::decode::anim_info(path),
    };
    save_cached(&t, tw, th);
    Some(t)
}

const CACHE_MAGIC: &[u8; 4] = b"GOT1";

const CACHE_HEAD: usize = 28;

/// Keyed by path, file size and time, thumbnail size and background.
fn cache_file(path: &str, tw: usize, th: usize) -> Option<PathBuf> {
    let m = fs::metadata(path).ok()?;
    let time = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let bg = pixel(window_bg());
    let bytes = path.to_lowercase().into_bytes().into_iter()
        .chain(m.len().to_le_bytes())
        .chain(time.to_le_bytes())
        .chain((tw as u32).to_le_bytes())
        .chain((th as u32).to_le_bytes())
        .chain(bg.to_le_bytes());
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)); // FNV-1a
    Some(exe_file("thumbs").join(format!("{hash:016x}.bin")))
}

pub(crate) fn cached_thumb(path: &str, tw: usize, th: usize) -> Option<Thumb> {
    let b = fs::read(cache_file(path, tw, th)?).ok()?;
    if b.len() != CACHE_HEAD + tw * th * 4 || &b[..4] != CACHE_MAGIC {
        return None;
    }
    let n = |i: usize| u32::from_le_bytes(b[4 + i * 4..8 + i * 4].try_into().unwrap());
    if (n(0), n(1)) != (tw as u32, th as u32) {
        return None;
    }
    Some(Thumb {
        path: path.to_string(),
        name: Path::new(path).file_name()?.to_string_lossy().into_owned(),
        size: fs::metadata(path).map_or(0, |m| m.len()),
        ready: true,
        px: b[CACHE_HEAD..].chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect(),
        dims: (n(2) as usize, n(3) as usize),
        anim: (n(4) as usize, n(5)),
    })
}

fn save_cached(t: &Thumb, tw: usize, th: usize) {
    let Some(file) = cache_file(&t.path, tw, th) else { return };
    let mut b = Vec::with_capacity(CACHE_HEAD + t.px.len() * 4);
    b.extend(CACHE_MAGIC);
    for v in [tw as u32, th as u32, t.dims.0 as u32, t.dims.1 as u32, t.anim.0 as u32, t.anim.1] {
        b.extend(v.to_le_bytes());
    }
    for p in &t.px {
        b.extend(p.to_le_bytes());
    }
    let tmp = file.with_extension("tmp");
    let _ = fs::create_dir_all(exe_file("thumbs"));
    if fs::write(&tmp, &b).and_then(|_| fs::rename(&tmp, &file)).is_err() {
        let _ = fs::remove_file(&tmp); // a read-only folder just goes without the cache
    }
}

/// Removes entries no history item uses now.
pub(crate) fn prune_thumb_cache() {
    let (tw, th) = (dash().tw, dash().th);
    let history = history_read();
    std::thread::spawn(move || {
        let Some(history) = history else { return };
        let keep: Vec<PathBuf> = history.iter().filter_map(|p| cache_file(p, tw, th)).collect();
        for e in fs::read_dir(exe_file("thumbs")).into_iter().flatten().flatten() {
            if !keep.contains(&e.path()) {
                let _ = fs::remove_file(e.path());
            }
        }
    });
}

/// A blank thumbnail shown at once, so the dashboard opens without decoding any image.
pub(crate) fn placeholder_thumb(path: &str, tw: usize, th: usize) -> Option<Thumb> {
    let bg = pixel(window_bg()) & 0x00FF_FFFF;
    Some(Thumb {
        path: path.to_string(),
        name: Path::new(path).file_name()?.to_string_lossy().into_owned(),
        size: fs::metadata(path).map_or(0, |m| m.len()),
        ready: false,
        px: vec![0xFF00_0000 | bg; tw * th],
        dims: (0, 0),
        anim: (1, 0),
    })
}

pub(crate) fn rescale(px: &[u32], ow: usize, oh: usize, nw: usize, nh: usize) -> Vec<u32> {
    let (sx, sy) = (nw as f32 / ow as f32, nh as f32 / oh as f32);
    (0..nw * nh)
        .map(|k| {
            let (x, y) = ((k % nw) as f32, (k / nw) as f32);
            if sx < 1.0 {
                box_avg(px, ow, oh, x / sx, y / sy, (x + 1.0) / sx, (y + 1.0) / sy)
            } else {
                sample(px, ow, oh, (x + 0.5) / sx - 0.5, (y + 0.5) / sy - 0.5)
            }
        })
        .collect()
}

pub(crate) const WM_THUMB: u32 = WM_APP + 5;

pub(crate) const WM_PREVIEW: u32 = WM_APP + 6;

static THUMB_GEN: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn cancel_thumbs() {
    THUMB_GEN.fetch_add(1, Ordering::Relaxed);
}

/// Builds the thumbnails on one worker thread and posts each to the dashboard as it is done, so a
/// history full of big photos never freezes the window.
pub(crate) fn spawn_thumbs(paths: Vec<String>) {
    let d = dash();
    let (hwnd, tw, th) = (d.hwnd as usize, d.tw, d.th);
    let gen = THUMB_GEN.load(Ordering::Relaxed);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = cores.clamp(1, 4).min(paths.len());
    // taken in list order, so the top fills in first
    let queue = std::sync::Arc::new((paths, AtomicUsize::new(0)));
    for _ in 0..workers {
        let queue = queue.clone();
        std::thread::spawn(move || {
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok(); // WIC needs COM on this thread
            let (paths, next) = &*queue;
            while let Some(p) = paths.get(next.fetch_add(1, Ordering::Relaxed)) {
                if THUMB_GEN.load(Ordering::Relaxed) != gen {
                    break;
                }
                let thumb = std::panic::catch_unwind(|| make_thumb(p, tw, th)).ok().flatten();
                let msg = Box::into_raw(Box::new((p.clone(), thumb)));
                if unsafe { PostMessageW(hwnd as HWND, WM_THUMB, 0, msg as isize) } == 0 {
                    drop(unsafe { Box::from_raw(msg) }); // dashboard already gone: the app is quitting
                    break;
                }
            }
            if com {
                unsafe { CoUninitialize() };
            }
        });
    }
}

pub(crate) fn spawn_preview(path: String) {
    const MAX_FRAMES: usize = 300;
    let d = dash();
    let (hwnd, tw, th) = (d.hwnd as usize, d.tw, d.th);
    std::thread::spawn(move || {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let preview = std::panic::catch_unwind(|| {
            let (gw, gh, frames, delays) = decode(&path, MAX_FRAMES).ok()?;
            Some(Preview { path: path.clone(), frames: frames.iter().map(|f| fit(f, gw, gh, tw, th)).collect(), delays })
        })
        .ok()
        .flatten();
        let msg = Box::into_raw(Box::new((path, preview)));
        if unsafe { PostMessageW(hwnd as HWND, WM_PREVIEW, 0, msg as isize) } == 0 {
            drop(unsafe { Box::from_raw(msg) });
        }
        if com {
            unsafe { CoUninitialize() };
        }
    });
}

/// Mixes `src` over the opaque pixel `dst`; `a` is the coverage 0..1.
pub(crate) fn mix(dst: u32, src: u32, a: f32) -> u32 {
    (0..3).fold(0xFF00_0000, |o, i| {
        let (d, s) = (((dst >> (i * 8)) & 0xFF) as f32, ((src >> (i * 8)) & 0xFF) as f32);
        o | ((d + (s - d) * a + 0.5) as u32) << (i * 8)
    })
}

/// Small green dot with a thin white ring in the top-right corner of a thumbnail.
/// Edges are anti-aliased from the distance to the circle, so they stay smooth at any DPI.
pub(crate) fn draw_open_badge(px: &mut [u32], tw: usize, scale: f32) {
    let (r, ring) = (5.0 * scale, 1.5 * scale);
    let (cx, cy) = (tw as f32 - r - ring - 6.0 * scale, r + ring + 6.0 * scale);
    let th = px.len() / tw;
    for y in 0..th {
        for x in 0..tw {
            let dist = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let outer = (r + ring + 0.5 - dist).clamp(0.0, 1.0);
            if outer > 0.0 {
                let p = &mut px[y * tw + x];
                *p = mix(*p, 0xFFFF_FFFF, outer);
                *p = mix(*p, 0xFF22_C55E, (r + 0.5 - dist).clamp(0.0, 1.0));
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_round_trips_and_follows_the_file() {
        let img = std::env::temp_dir().join("gif_overlay_cache_test.gif");
        fs::write(&img, b"first").unwrap();
        let path = img.to_str().unwrap();
        let t = Thumb { path: path.into(), name: "x".into(), size: 5, ready: true, px: (0..12).collect(), dims: (40, 30), anim: (7, 700) };
        save_cached(&t, 4, 3);
        let c = cached_thumb(path, 4, 3).unwrap();
        assert_eq!((c.px, c.dims, c.anim, c.ready), (t.px.clone(), (40, 30), (7, 700), true));
        assert!(cached_thumb(path, 8, 6).is_none(), "another size");
        let entry = cache_file(path, 4, 3).unwrap();
        fs::write(&img, b"changed!").unwrap();
        assert!(cached_thumb(path, 4, 3).is_none(), "the file changed");
        let _ = fs::remove_file(entry);
        let _ = fs::remove_file(img);
    }
}


