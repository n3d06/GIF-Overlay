[![Download GIF-Overlay](https://img.shields.io/sourceforge/dt/gif-overlay.svg)](https://sourceforge.net/projects/gif-overlay/files/latest/download) [![Download GIF-Overlay](https://img.shields.io/sourceforge/dm/gif-overlay.svg)](https://sourceforge.net/projects/gif-overlay/files/latest/download)[![Download GIF-Overlay](https://img.shields.io/sourceforge/dw/gif-overlay.svg)](https://sourceforge.net/projects/gif-overlay/files/latest/download)[![Download GIF-Overlay](https://img.shields.io/sourceforge/dd/gif-overlay.svg)](https://sourceforge.net/projects/gif-overlay/files/latest/download)
# GIF Overlay - Minimalist GIF & Image Viewer

**GIF Overlay** is a lightweight, high-performance GIF and static image (PNG, JPG, BMP, TIFF, WebP) viewer for Windows, built with **Rust** and the native Win32 API. It focuses on minimalism, efficiency, and a premium aesthetic, allowing you to pin images on top of other windows with a unique translucency effect.

## 🎬 Demo Video

[▶ Watch the demo video](https://github.com/user-attachments/assets/86e83e9f-0311-4c02-abf9-e0740fbb4a06)


## ✨ Key Features

- **Native Rust + Win32:** A tiny (under 1 MB) single exe, no runtime required.
- **Single Instance:** Launching the exe again (or "Open With" on another file) reuses the running app: it brings the dashboard to the front, or opens the file in a new window.
- **History Dashboard:** Launching the app directly (with no windows to restore) opens a dashboard of the images you opened before (empty on first run). Double-click an item to open it in a new window (you can have several open at once), `Add image` or drag one or more files in (up to 10 at once) to add them, press Delete or right-click to remove it. "Open With" skips the dashboard.
- **Hide / show everything:** `Ctrl+Alt+G` (works from any app) hides every image window and brings them back; also under Window > Hide / show all windows. `Ctrl+Alt+L` locks or unlocks every window at once.
- **Languages:** English, Tiếng Việt, 简体中文, 繁體中文, 日本語, 한국어, Español, Français, Deutsch, Italiano, Português, Русский, Українська, Polski, Türkçe, Bahasa Indonesia, ไทย and हिन्दी. The app starts in the display language of Windows (English when it is not one of these); change it any time under View > Language. A text with no translation shows in English.
- **Light / dark theme:** follows Windows (title bar, menu bar, list, thumbnails and both right-click menus); pick Light or Dark yourself under View > Theme. System dialogs (Open, message boxes) are drawn by Windows and keep its own look.
- **Session restore:** the images that were open when you quit come back at the next start, each with its position, size, opacity, lock, rotation and flips (saved in `session.txt` next to the exe). When none were open, the dashboard opens instead. Turn it off with File > Reopen windows on start. File > Start with Windows launches the app quietly at login (windows come back, otherwise it waits in the taskbar).
    - A File / View / Window / Help menu bar holds Add image, Paste, Clear history, Sort, the list of open images (with Minimize all, Restore all, Close all windows), How to use, Set as default viewer and Report a bug.
    - Help shows the current version and `Check for updates` compares it with the latest GitHub release when you click it. `Check for updates automatically` is on by default: the app asks GitHub at most once a day when it starts, and tells you only about a version you have not been told about yet. Untick it in the Help menu to stop all update requests. It never downloads or installs anything by itself.
    - Images that already have a window are marked with a green dot and "(open)"; opening one again brings its window to the front instead of duplicating it.
    - View menu: sort by recently opened, name (A–Z or Z–A) or file size (largest or smallest first); the choice is remembered.
    - `Clear history` empties the list after a confirmation (your image files are never touched).
- **Paste & Open from a link:** `Ctrl+V` opens a screenshot, a copied file or an `http(s)` image link from the clipboard in a new window. Pasted images are kept in a `pasted` folder next to the exe for as long as they are in the history.
- **Animated formats:** GIF, animated WebP and APNG play with their own frame timing; AVIF opens as a still image when the Windows AV1/AVIF codec is installed.
- **Always on Top:** Pin images over other applications—perfect for tracing, references, or desktop decoration.
- **Translucent Background:** Fully transparent window borders, showing only the image content.
- **Adjustable Opacity:** Slide to adjust transparency for a see-through effect.
- **Flexible Transforms:** 
    - Rotate Left/Right (90° increments).
    - Flip Horizontally/Vertically.
- **Dynamic Resizing:** 
    - Scale via Ctrl + Mouse Wheel.
    - Drag the corner (proportional) or the right/bottom edge (width or height only), or choose a preset scale (25%–300%) in the context menu.
- **High DPI Support:** Crisp rendering on all displays (4K, high-scale laptops).
- **Settings Persistence:** Remembers window opacity and lock state; the dashboard remembers your recent images.

## 🚀 How to Use

### Installation

**Download**
1. Download `GIF-Overlay-Setup-x64.exe` from the [Releases](https://github.com/n3d06/GIF-Overlay/releases) section.
2. Run the installer to register the application.
3. Right-click any image or `.gif` file -> **Open With** -> Select **GIF Overlay**.

### Controls
- **Move:** Left-click and drag the image (ensure window is unlocked).
- **Resize:** Hover the image to show the handles. Drag the corner to scale (keeps the aspect ratio), the right edge to change only the width, the bottom edge to change only the height. `Ctrl + Mouse Wheel` and the presets in Settings also work.
- **Context Menu (Right-Click):**
    - **Lock Window:** Prevent accidental moving or resizing (click-through; Ctrl+click to unlock).
    - **Dashboard:** Show the history dashboard to open a second (or third...) image in its own window. Every window has its own size, opacity, transforms and lock.
    - **Replace this image...:** Swap the image in this window for another GIF, PNG, JPG, BMP, TIFF, WebP, APNG or AVIF file.
    - **Paste image or link (Ctrl+V)**, **Copy image (Ctrl+C)** and **Show in folder.**
    - **Settings:** Scale presets, Opacity, Transform (Rotate, Flip) and Reset to Default.
    - **Always on Top**, **Pause / Play (Space)** (only for animations).
    - **Close window (Esc):** Close this window. Closing the last one quits unless the dashboard is showing.
    - **Quit GIF Overlay:** Close every window.
- **Keys:** `Esc` close, `Shift` + mouse wheel opacity, `Space` pause, `Left` / `Right` previous / next frame, `-` / `+` GIF speed (0.25x to 4x, also in the right-click menu), hover an animation for the frame counter and progress bar, `Up` / `Down` opacity, `Ctrl+C` copy the image, `Ctrl+V` paste, `Ctrl+O` add images, `0` fit to screen, `1` show at 100% (a double-click on the image switches between the two), `Ctrl+Shift+C` copy the file itself (a GIF keeps moving when pasted into a chat), `Ctrl+Shift+T` reopen the window you closed last.
- **Dashboard:** Ctrl+click, Shift+click or `Ctrl+A` selects several thumbnails; `Enter` opens them (up to 10), `Delete` removes them, `Ctrl+C` copies the files (and their paths as text). Right-click a thumbnail - Open, Show in folder, Copy file, Copy path, Remove; on empty space - Add image, Paste.

## 🛠 Development

To build from source:

1. Install [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools.
2. Clone the repository.
3. Build and run:
   ```bash
   cargo run --release -- docs/demo1.gif
   ```

### Project layout

| Path | What it holds |
|---|---|
| `src/main.rs` | startup, single-instance hand-over, shared constants, tests |
| `src/overlay.rs`, `src/render.rs` | the overlay window and its software rendering |
| `src/dashboard.rs`, `src/thumbs.rs` | the dashboard window and its thumbnails |
| `src/decode.rs` | GIF / APNG / animated WebP decoders, WIC for everything else |
| `src/loader.rs`, `src/clipboard.rs`, `src/update.rs` | loading on worker threads, paste / copy, update check |
| `src/settings.rs`, `src/history.rs`, `src/session.rs` | files written next to the exe |
| `src/ids.rs`, `src/lang.rs`, `src/util.rs` | menu / timer ids, translations, small helpers |
| `web/` | the project page (GitHub Pages) |
| `docs/` | demo files |

## 🔏 Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

Only the files built by the [CI/CD pipeline](.github/workflows/pipeline.yml) from this repository are signed: `GIF-Overlay.exe` and `GIF-Overlay-Setup-x64.exe`. Nothing built on a personal machine is signed.

Team roles:
- Committers and reviewers: [n3d06](https://github.com/n3d06)
- Approvers: [n3d06](https://github.com/n3d06)

Every release is approved by hand before it is signed.

### Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it, with these exceptions:
- **Update check:** on start it asks the GitHub API (`api.github.com`) for the latest release. It is on by default and can be turned off in the **Help** menu.
- **Pasting a link:** when you paste an image URL, the app downloads that image from the address you gave.

No personal data, usage data or telemetry is collected.

## 📜 License
Released under the MIT License. Feel free to use and customize!

---
Developed by **n3d06**

