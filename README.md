<p align="center"><img src="assets/logo.svg" alt="WinRust + Chrome Rust" width="112"></p>

<h1 align="center">WinRust + Chrome Rust</h1>

<p align="center">
  <b>The Complete, Fully Optimized Windows Shell + Native Browser Suite — Rebuilt in Pure Rust.</b><br>
  18 native components · 16 verified bug fixes &amp; optimizations · Zero Electron · Zero .NET · Zero telemetry
</p>

<p align="center">
  <a href="https://github.com/minhduonggold168-stack/windowrust-chromerust/releases/latest"><img src="https://img.shields.io/github/v/release/minhduonggold168-stack/windowrust-chromerust?style=for-the-badge&logo=github&label=release&color=30A46C" alt="Latest release"></a>
  <a href="https://github.com/minhduonggold168-stack/windowrust-chromerust/releases"><img src="https://img.shields.io/github/downloads/minhduonggold168-stack/windowrust-chromerust/total?style=for-the-badge&label=downloads&color=2C2C30" alt="Downloads"></a>
  <a href="https://github.com/minhduonggold168-stack/windowrust-chromerust/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/minhduonggold168-stack/windowrust-chromerust/release.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=release%20build" alt="Release build"></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0078D4?style=flat-square" alt="Windows 10 | 11 x64">
  <img src="https://img.shields.io/badge/Rust-pure%20native-B7410E?style=flat-square&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/components-18%20bundled-30A46C?style=flat-square" alt="18 components">
  <img src="https://img.shields.io/badge/bugs%20fixed-16%20verified-30A46C?style=flat-square" alt="16 verified fixes">
  <img src="https://img.shields.io/badge/license-MIT%20%7C%20Apache--2.0-555?style=flat-square" alt="License">
</p>

<p align="center">
  <a href="https://github.com/minhduonggold168-stack/windowrust-chromerust/releases/latest"><b>Download Setup</b></a> ·
  <a href="#16-verified-fixes--optimizations">16 Fixes</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#18-components-included">Components</a> ·
  <a href="#chrome-rust-browser">Chrome Rust</a> ·
  <a href="#dockjson-configuration">Dock Config</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#tóm-tắt-tiếng-việt">Tiếng Việt</a>
</p>

---

## Overview

**WinRust + Chrome Rust** is the **100% complete, fully optimized open-source release** combining the lightweight Rust Windows desktop suite ([`HuhDept/WinRust`](https://github.com/HuhDept/WinRust) fork) with **Chrome Rust**, a minimalist native Rust + WebView2 daily-driver browser featuring built-in 144p-4K YouTube media downloading.

Every binary is compiled natively to Windows x64, portable by design (zero hardcoded drive paths), privacy-first (no telemetry, no bundled trackers), and tested with **900+ automated unit tests** plus isolated GDI/USER handle-leak benchmarks.

> [!NOTE]
> Release binaries are built automatically by GitHub Actions from public source code and include `SHA256SUMS.txt`. Because they are unsigned open-source builds, Windows SmartScreen may prompt on first run. Shell replacement components (`topbar`, `rust-explorer`) are optional and fully reversible.

---

## Benchmarks

Measured on real Windows 11 x64 hardware (release profile, before vs. after optimization):

| Metric | Before | After | Improvement |
|---|---:|---:|---|
| `topbar.exe` Private RAM (idle) | `108.6 MB` | **`40.5 MB`** | **`-68.1 MB` (`-62.7%`)** |
| `topbar.exe` Handles (idle) | `811` | **`702`** | **`-109 handles`** |
| `rust-explorer.exe` Private / WS | `14.0 / 46.4 MB` | **`13.4 / 43.9 MB`** | Lower footprint |
| Dock hover sweep (`1,000` frames, `--release`) | Unbounded GDI+ | **`p50 0.808 ms · p95 0.896 ms · p99 0.982 ms`** | **~8.9x faster** than `8 ms` @ 120Hz |
| GDI / USER handle delta (`1,000` frames) | Recreated per icon | **`0 -> 0` GDI / `2 -> 2` USER** | **Zero leak** |
| Dock idle CPU (after settle `< 1s`) | Active loop | **Timer stopped (`0%` idle CPU)** | Event-driven |

---

## 16 Verified Fixes & Optimizations

| # | Area | Fix / Optimization |
|---|---|---|
| 1 | `topbar/liquid.rs` | Disabled unconditional WGPU `Headless` spin-up by default (opt-in via `liquid_gpu: true` or `WINRUST_LIQUID_GPU=1`), cutting **`topbar.exe` Private RAM by -62.7%** with crisp native frosted glass (`rgba(28,28,30,0.78)` dark / `rgba(242,242,247,0.76)` light + `1px` specular inner hairline). |
| 2 | `topbar/liquid.rs` | Fixed translucent alpha preservation (`reconcile_alpha`) and premultiplied source-over blending (`blend`) so frosted glass stays translucent while GDI text remains opaque and sharp. |
| 3 | `topbar/liquid.rs` | Eliminated retained redundant full-frame buffers (`cap_px`, `was`, `last`, `TILT.frame`) and capped surface cache to `4` live entries. |
| 4 | `topbar/mac.rs` | Capped icon bitmap cache (`BMPS` <= `96`, cached `(w, h)`), added bounded tray icon cache (`TRAY_BMPS` <= `32`), and reused a single `GpGraphics` context across the entire dock icon pass. |
| 5 | `topbar/dock_anim.rs` | Added decoupled spring physics engine (`Spring` sub-stepped, `dt <= 0.05s` clamp, NaN guard, `QpcClock`, Cosine Bell magnification, running dot, launch/attention bounce, `0.91x` click squash, `5px` drag reorder, tooltip/`genie_lite`), auto-stopping frame timer once settled (`0%` idle CPU). |
| 6 | `topbar/main.rs` | Fixed invisible corner click blocking via `WM_NCHITTEST` returning `HTTRANSPARENT` outside the pill, rounded corners, and active magnified icons; guaranteed `ReleaseCapture()` + `cancel_drag()` on `WM_LBUTTONUP`, `WM_CANCELMODE`, `WM_CAPTURECHANGED`, `WM_KILLFOCUS`, `Esc`, and `WM_DESTROY`. |
| 7 | `topbar/ram_guard.rs` | Added lightweight read-only **`RAM XX%`** chip (`Consolas` tabular digits) and frosted-glass Top-5 process popover with strict Protected Allowlist and manual soft-close (`WM_CLOSE` only, refusing protected/system apps; zero auto-kill or auto-trim). |
| 8 | `topbar/{run,clip,events,switcher,appmenu}.rs` | Hardened `WH_KEYBOARD_LL` / window-event / drag-hook state reset paths and removed unsafe panics so focus switches or canceled drags never stick keys or clicks. |
| 9 | `rust-explorer/main.rs` | Fixed clean shutdown on `WM_CLOSE` so closing the main window exits cleanly with zero lingering hidden processes. |
| 10 | `rust-explorer/pins.rs` | Replaced machine-specific pins with dynamic Windows user-folder discovery (`Desktop`, `Downloads`, `Documents`, `Pictures`) preserving user customizations. |
| 11 | `rust-explorer/{desk_thumbs,desk_icons,desk_alpha,sh}.rs` | Added hard cache caps (`96`/`96`/`128`/`128`) with `shrink_to_fit()` to prevent unbounded RAM growth over long sessions. |
| 12 | `rtaskmgr-win32/{res,app,main,store}.rs` | Capped `ResCache` at `256` entries (destroying evicted `HICON` handles), added edge-triggered `SetProcessWorkingSetSize` trim when hidden in tray, and fixed default tray prompt behavior. |
| 13 | `rust-search/{rs-launcher,mods_rt}.rs` | Cleared/shrunk transient search buffers on `SW_HIDE`, capped icon cache at `64`, trimmed working set when hidden, and replaced `.lock().unwrap()` with poison-safe recovery in UI handlers. |
| 14 | `chrome-rust/yt.rs` | Fixed YouTube "audio-only 64 kbps" extraction bug with hybrid `yt-dlp` + `ffmpeg` support covering **144p-4K Video**, high-bitrate **Full Audio**, **Thumbnail** download, live-stream detection, and safe cancellation cleanup. |
| 15 | `chrome-rust/{browser,main,db}.rs` | Fixed multi-tab reordering by replacing HTML5 drag-and-drop with smooth horizontal **Pointer Events** dragging (respecting pinned tab boundary, `5px` threshold, safe cleanup) and moving the single `+` button right after the last tab, persisted in SQLite. |
| 16 | `chrome-rust/browser.rs` | Added real popup `NewWindowRequested` deferral preserving `window.opener` and shared `CoreWebView2Environment` cookies for seamless **Google OAuth / Passkeys** login, strict IPC isolation, and `TrySuspend` for idle background tabs. |

---

## 18 Components Included

| Section | Component | Description |
|---|---|---|
| **Shell** | `topbar` | Lightweight floating macOS-style Dock/Taskbar with spring animations, frosted glass, `RAM XX%` popover |
| **Shell** | `reshell` | Watchdog + refresh-rate helper for safe shell restoration |
| **Shell** | `oxid-settings` | Visual style, glass, and Dock appearance editor |
| **Shell** | `rust-explorer` | Fast tabbed Win32 File Explorer replacement (optional shell mode) |
| **Shell** | `rs-shell` | Optional lightweight shell launcher |
| **Replacements** | `rust-search` (`rs`, `rs-launcher`) | Instant NTFS file search (`Alt+Space`) |
| **Replacements** | `rtaskmgr-win32` (`Task manager`) | Fast native Rust Task Manager |
| **Replacements** | `wintools` | Native Notepad, Calculator, Regedit, Event Viewer, Device/Disk Manager |
| **Apps** | **`chrome-rust`** | **Minimalist native WebView2 browser + 144p-4K YouTube downloader** |
| **Apps** | `photoview` | Instant image viewer with EXIF rotation |
| **Apps** | `wiztree` | Fast MFT disk treemap analyzer (`WinRust Disk`) |
| **Apps** | `rust-settings` | Display, sound, theme, and night-light settings |
| **Apps** | `rs-wallpaper` | Lightweight wallpaper helper |
| **Apps** | `rust-shortcuts` | Global & per-app shortcut manager with conflict detection |
| **Apps** | `rs-du` | MFT disk cleanup utility |
| **Cleanup (opt-in)** | `debloat` | Reversible Windows telemetry/ads policy toggle |
| **Cleanup (opt-in)** | `purge` | Explicit opt-in app removal utility |

---

## Chrome Rust Browser

- **Matte native aesthetic:** Neutral dark surfaces (`#161617`, `#202022`, `#28282B`, `#2C2C30`), single muted green accent (`#30A46C`), `Consolas` tabular numerals, zero bloat, zero emoji.
- **Google Sign-In & Daily Browsing:** Shared persistent WebView2 profile under `%LOCALAPPDATA%\chrome-rust\`, real OAuth popups, WebAuthn/Passkeys, Incognito mode, Bookmarks Bar (`Ctrl+Shift+B`), History (`Ctrl+H`), Downloads (`Ctrl+J`), Find (`Ctrl+F`), per-domain Zoom, HTML5 Fullscreen (`F11`), DevTools (`F12`), IME-safe shortcuts.
- **Smooth Tab Management:** Pointer Events horizontal drag-to-reorder, pinned tabs, mute/unmute indicator, single `+` button positioned immediately after the last tab, SQLite session restore.
- **YouTube Downloader (144p-4K):** 3-tab popover (**Video**, **Audio**, **Thumbnail**), live-stream detection, one-click optional `yt-dlp`/`ffmpeg` install, throttled progress, clean cancel & folder reveal.

---

## Quick Install

1. Open [Releases](https://github.com/minhduonggold168-stack/windowrust-chromerust/releases/latest).
2. Download **`WinRust-ChromeRust-Setup.exe`** (or standalone **`chrome-rust.exe`**) and `SHA256SUMS.txt`.
3. Optionally verify checksum in PowerShell:
   ```powershell
   Get-FileHash .\WinRust-ChromeRust-Setup.exe -Algorithm SHA256
   ```
4. Run **`WinRust-ChromeRust-Setup.exe`** and pick only the components you want. Safe apps (`chrome-rust`, `photoview`, `wiztree`, `rust-settings`, `rust-shortcuts`) do not replace Windows shell components.

---

## `dock.json` Configuration

Auto-generated on first run at `%LOCALAPPDATA%\WinRust\dock.json` (no hardcoded drive paths):

```json
{
  "magnification_enabled": true,
  "base_icon_size": 42.0,
  "max_scale": 1.45,
  "effect_radius": 2.30,
  "spacing": 8.0,
  "auto_hide": false,
  "reduced_motion": false,
  "minimize_effect": "genie_lite",
  "show_utilities": true,
  "liquid_gpu": false,
  "pinned_order": []
}
```

Set `"liquid_gpu": true` (or `WINRUST_LIQUID_GPU=1`) only if you want the optional WGPU `rust-glass` shader backend instead of the low-RAM native frosted glass renderer.

---

## Build from Source

Requires Windows 10/11 x64, Rust `stable` (MSVC toolchain), and Windows SDK.

```powershell
git clone https://github.com/minhduonggold168-stack/windowrust-chromerust.git
cd windowrust-chromerust
powershell -ExecutionPolicy Bypass -File scripts\build-all.ps1
```

Outputs:
- Installer: `target\release\plugin-launcher.exe`
- Standalone browser: `plugins\chrome-rust\target\release\chrome-rust.exe`

Run tests:
```powershell
cargo test -p topbar -p reshell -p rust-explorer -p rtaskmgr-win32 -- --skip native_write_enumerate_delete
cargo test --manifest-path plugins/rust-search/Cargo.toml
cargo test --manifest-path plugins/chrome-rust/Cargo.toml
```

---

## Privacy & Safety

- **Zero telemetry, zero tracking, zero hardcoded local paths.**
- All user settings and profiles stay inside standard Windows env dirs (`%LOCALAPPDATA%\WinRust\`, `%LOCALAPPDATA%\chrome-rust\`, `%APPDATA%\WinRust\`).
- `ram_guard.rs` never kills processes automatically and never calls `EmptyWorkingSet`; manual `WM_CLOSE` is hard-blocked on system/protected apps.
- Every hook releases capture cleanly on `Esc`, `WM_KILLFOCUS`, `WM_CANCELMODE`, `WM_CAPTURECHANGED`, and `WM_DESTROY`.

---

## Tóm tắt tiếng Việt

**WinRust + Chrome Rust** là **bản mã nguồn mở hoàn thiện 100%**, đã tối ưu toàn diện hiệu năng/RAM và khắc phục **16 lỗi thực tế** trên toàn bộ **18 thành phần native Rust** (kèm trình duyệt **Chrome Rust** hỗ trợ đa tab kéo thả mượt, đăng nhập Google/OAuth và tải YouTube 144p-4K, Audio chất lượng cao, Thumbnail):

- **Giảm -62.7% Private RAM của `topbar.exe`** (`108.6 MB` -> **`40.5 MB`**), giảm `-109` handles.
- **Dock mượt chuẩn macOS (`dock_anim.rs`)**: `p50 0.808ms`, `p95 0.896ms`, `p99 0.982ms`, **`0` rò rỉ GDI/USER handles** qua 1.000 frame quét chuột, CPU nghỉ `0%`, click-through `HTTRANSPARENT` ngoài vùng pill/góc bo.
- **Theo dõi RAM thông minh (`ram_guard.rs`)**: chip `RAM XX%` mở popover Top 5 tiến trình chỉ đọc + nút đóng mềm thủ công (`WM_CLOSE`), khóa cứng bảo vệ tiến trình hệ thống/driver.
- **Build tự động trên GitHub Actions:** mỗi lần đẩy lên `main` hoặc gắn tag `v*`, workflow tự chạy test, đóng gói `WinRust-ChromeRust-Setup.exe` + `chrome-rust.exe` + `SHA256SUMS.txt` và đăng bản **GitHub Release** tự động.
- **Sạch dữ liệu cá nhân:** toàn bộ đường dẫn đều dùng biến môi trường Windows chuẩn, không telemetry, mã nguồn công khai minh bạch.

---

## Credits & License

- Built on top of the open-source [`HuhDept/WinRust`](https://github.com/HuhDept/WinRust) project.
- Dual-licensed under **[MIT](LICENSE-MIT)** or **[Apache-2.0](LICENSE-APACHE)**, at your option.
- If you find this release useful, consider starring the repository so more Windows + Rust enthusiasts can discover it.
