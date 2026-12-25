#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod browser;
mod db;
mod shell_io;
mod yt;

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Fullscreen, Theme as WindowTheme, Window, WindowBuilder, WindowId};
use tokio_util::sync::CancellationToken;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{Rect, Theme as WebTheme, WebView, WebViewBuilder, WebViewBuilderExtWindows};

use crate::browser::{AdblockState, BrowserEvent, BrowserShortcut, ClosedTabStack};
use crate::db::{now_unix, BrowserDb, BrowserSettings};

const CHROME_HTML: &str = include_str!("../ui/chrome.html");
const CHROME_BASE_HEIGHT: f64 = 76.0;
const CHROME_BM_BAR_EXTRA: f64 = 28.0;
const CHROME_FIND_EXTRA: f64 = 50.0;
const MAX_ACTIVE_DL_MEMORY: usize = 40;
const CF_UNICODETEXT_ID: u32 = 13;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ChromeMsg {
    NewTab,
    NewTabNext { tab_id: u64 },
    DuplicateTab { tab_id: u64 },
    TogglePinTab { tab_id: u64 },
    ToggleMuteTab { tab_id: u64 },
    ReloadTab { tab_id: u64 },
    CloseOtherTabs { tab_id: u64 },
    CloseTabsRight { tab_id: u64 },
    ActivateTab { tab_id: u64 },
    CloseTab { tab_id: u64 },
    CloseActiveTab,
    ReopenTab,
    MoveTab { tab_id: u64, to_index: usize },
    NextTab,
    PrevTab,
    Back,
    Forward,
    Reload,
    HardReload,
    Stop,
    Navigate { input: String },
    OpenUrlTab { url: String },
    OmniboxSuggest { query: String },
    ToggleBookmark,
    SiteToggleWhitelist { host: String },
    SiteClearData { host: String },
    Overlay { popover: bool, find: bool },
    MenuAction { action: String },
    ZoomReset,
    FindStart { term: String },
    FindNext { term: String },
    FindPrev { term: String },
    FindStop,
    YtDownloadVideo { stream_id: String },
    YtDownloadAudio { stream_id: String },
    YtDownloadThumbnail { as_png: bool },
    InstallYtTools,
    PauseDownload { id: i64 },
    ResumeDownload { id: i64 },
    CancelDownload { id: i64 },
    RetryDownload { id: i64 },
    OpenFile { path: String },
    RevealFile { path: String },
    OpenDownloadDir,
    PickDownloadDir,
    FocusContent,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum InternalMsg {
    Navigate { input: String },
    NewtabGet,
    HistoryList { query: String },
    HistoryDelete { id: i64 },
    HistoryClear,
    BookmarksList,
    BookmarkAdd {
        title: String,
        url: String,
        #[serde(default)]
        folder: String,
    },
    BookmarkEdit {
        id: i64,
        title: String,
        url: String,
        folder: String,
    },
    BookmarkDelete { id: i64 },
    ImportBookmarksHtml,
    DownloadsList {
        #[serde(default = "default_all")]
        kind: String,
    },
    DownloadDelete { id: i64 },
    DownloadsClear,
    SettingsGet,
    SettingsSave { settings: BrowserSettings },
    PickDownloadDir,
    PickToolsDir,
    InstallYtTools,
    WhitelistRemove { host: String },
    ClearBrowsingDataRange {
        range: String,
        history: bool,
        cookies: bool,
        cache: bool,
        downloads: bool,
    },
    OpenFile { path: String },
    RevealFile { path: String },
    OpenDownloadDir,
}

fn default_all() -> String {
    "all".to_string()
}

#[derive(Clone, Serialize)]
struct TabSummary {
    id: u64,
    title: String,
    url: String,
    favicon_url: String,
    loading: bool,
    audio: bool,
    muted: bool,
    pinned: bool,
    suspended: bool,
}

struct TabState {
    id: u64,
    url: String,
    display_url: String,
    title: String,
    favicon_url: String,
    ready: bool,
    pending_url: Option<String>,
    loading: bool,
    can_back: bool,
    can_forward: bool,
    audio: bool,
    muted: bool,
    pinned: bool,
    suspended: bool,
    zoom: f64,
    last_zoom_host: String,
    last_active: Instant,
    yt_video_id: Option<String>,
    yt_probing: bool,
    yt_info: Option<yt::VideoInfo>,
    yt_probe_seq: u64,
    yt_probe_cancel: Option<CancellationToken>,
}

struct BrowserWindow {
    window: Window,
    tabs_host_hwnd: isize,
    chrome: WebView,
    incognito: bool,
    tabs: Vec<TabState>,
    active_tab_id: u64,
    closed_tabs: ClosedTabStack,
    bookmarks_bar_visible: bool,
    popover_open: bool,
    find_open: bool,
    overlay_open_flag: Arc<AtomicBool>,
    html_fullscreen: bool,
    win_fullscreen: bool,
    scale_factor: f64,
    win_w: u32,
    win_h: u32,
}

struct PopupWindow {
    window: Window,
    deferral_slot: u64,
}

#[derive(Clone)]
enum RetryJob {
    YtVideo {
        video_id: String,
        title: String,
        stream: yt::VideoStreamOption,
    },
    YtAudio {
        video_id: String,
        title: String,
        stream: yt::AudioStreamOption,
    },
    YtThumb {
        video_id: String,
        title: String,
        thumb_url: String,
        as_png: bool,
    },
}

struct DownloadRecord {
    id: i64,
    kind: String,
    dl_slot: Option<u64>,
    yt_cancel: Option<CancellationToken>,
    yt_seq: Option<u64>,
    retry: Option<RetryJob>,
    filename: String,
    path: String,
    state: String,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    size_bytes: Option<u64>,
    percent: Option<f32>,
    speed_bps: Option<f64>,
    eta: Option<String>,
    message: Option<String>,
}

#[derive(Serialize)]
struct DownloadView {
    id: i64,
    kind: String,
    filename: String,
    path: String,
    state: String,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    size_bytes: Option<u64>,
    percent: Option<f32>,
    speed_bps: Option<f64>,
    eta: Option<String>,
    message: Option<String>,
    can_pause: bool,
    can_retry: bool,
}

impl DownloadRecord {
    fn to_view(&self) -> DownloadView {
        DownloadView {
            id: self.id,
            kind: self.kind.clone(),
            filename: self.filename.clone(),
            path: self.path.clone(),
            state: self.state.clone(),
            downloaded_bytes: self.downloaded_bytes,
            total_bytes: self.total_bytes,
            size_bytes: self.size_bytes,
            percent: self.percent,
            speed_bps: self.speed_bps,
            eta: self.eta.clone(),
            message: self.message.clone(),
            can_pause: self.dl_slot.is_some() && self.state == "downloading",
            can_retry: self.retry.is_some(),
        }
    }
}

struct CliArgs {
    with_newtab: bool,
    smoke_log: Option<PathBuf>,
    urls: Vec<String>,
}

fn parse_cli() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut out = CliArgs {
        with_newtab: false,
        smoke_log: None,
        urls: Vec::new(),
    };
    while let Some(a) = args.next() {
        if a == "--with-newtab" {
            out.with_newtab = true;
        } else if a == "--smoke-log" {
            if let Some(p) = args.next() {
                out.smoke_log = Some(PathBuf::from(p));
            }
        } else if !a.starts_with('-') {
            out.urls.push(a);
        }
    }
    if out.with_newtab && !out.urls.is_empty() {
        out.urls.insert(0, browser::NEWTAB_DISPLAY.to_string());
    }
    out
}

fn append_smoke_log(path: Option<&PathBuf>, line: &str) {
    let Some(p) = path else { return };
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{line}");
    }
}

fn copy_text_to_clipboard(text: &str, owner_hwnd: isize) {
    let mut utf16: Vec<u16> = text.encode_utf16().collect();
    utf16.push(0);
    let bytes_len = utf16.len() * 2;
    unsafe {
        if OpenClipboard(Some(HWND(owner_hwnd as *mut _))).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes_len) {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
                let _ = GlobalUnlock(hmem);
                let _ = SetClipboardData(CF_UNICODETEXT_ID, Some(HANDLE(hmem.0)));
            }
        }
        let _ = CloseClipboard();
    }
}

fn send_to_chrome(chrome: &WebView, payload: &Value) {
    let js = format!("window.__onHost && window.__onHost({});", payload);
    let _ = chrome.evaluate_script(&js);
}

fn send_to_internal(tab_id: u64, payload: &Value) {
    if let Ok(s) = serde_json::to_string(payload) {
        browser::tab_post_internal_json(tab_id, &s);
    }
}

fn open_path_shell(
    owner_hwnd: isize,
    window_id: WindowId,
    path_str: &str,
    proxy: &EventLoopProxy<BrowserEvent>,
) {
    let p = Path::new(path_str);
    if let shell_io::OpenFallbackAction::PlayInInternalTab(media_path) =
        shell_io::open_file_interactive(owner_hwnd, p)
    {
        let token = browser::register_local_media(&media_path);
        let url = format!("{}/player?token={token}", browser::INTERNAL_ORIGIN);
        let _ = proxy.send_event(BrowserEvent::OpenNewTab {
            window_id,
            url,
            activate: true,
        });
    }
}

fn reveal_path_shell(owner_hwnd: isize, path_str: &str) {
    let p = Path::new(path_str);
    if let Err(msg) = shell_io::reveal_in_explorer(p) {
        shell_io::show_reveal_error(owner_hwnd, &msg);
    }
}

fn open_dir_shell(owner_hwnd: isize, dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    if let Err(msg) = shell_io::open_folder_shell(dir) {
        shell_io::show_reveal_error(owner_hwnd, &msg);
    }
}

fn prompt_and_remember_download_dir(
    owner_hwnd: isize,
    db: &BrowserDb,
    settings: &mut BrowserSettings,
    dl_dir_shared: &Arc<Mutex<PathBuf>>,
    windows: &HashMap<WindowId, BrowserWindow>,
    adblock: &AdblockState,
    tools: &yt::ToolPaths,
) -> Option<PathBuf> {
    let cur_dir = dl_dir_shared
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| yt::download_dir());
    let chosen = shell_io::pick_folder_dialog_with_initial(
        owner_hwnd,
        "Chọn thư mục lưu tệp tải về",
        Some(&cur_dir),
    )?;
    if !shell_io::confirm_disk_space_if_low(owner_hwnd, &chosen) {
        return None;
    }
    let _ = std::fs::create_dir_all(&chosen);
    settings.download_dir = chosen.to_string_lossy().into_owned();
    let _ = db.save_settings(settings);
    if let Ok(mut g) = dl_dir_shared.lock() {
        *g = chosen.clone();
    }
    push_state_all(windows, db, adblock, tools);
    Some(chosen)
}

fn current_tools(settings: &BrowserSettings, app_data_dir: &Path) -> yt::ToolPaths {
    let cfg_dir = {
        let t = settings.tools_dir.trim();
        (!t.is_empty()).then(|| PathBuf::from(t))
    };
    let app_tools = app_data_dir.join("tools");
    yt::detect_tools(cfg_dir.as_deref(), Some(&app_tools))
}

impl BrowserWindow {
    fn is_fullscreen(&self) -> bool {
        self.html_fullscreen || self.win_fullscreen
    }

    fn base_bar_logical(&self) -> f64 {
        CHROME_BASE_HEIGHT
            + if self.bookmarks_bar_visible {
                CHROME_BM_BAR_EXTRA
            } else {
                0.0
            }
    }

    fn apply_layout(&self) {
        if self.win_w == 0 || self.win_h == 0 {
            return;
        }
        let w_i = self.win_w.min(i32::MAX as u32) as i32;
        let h_i = self.win_h.min(i32::MAX as u32) as i32;

        if self.is_fullscreen() {
            let _ = self.chrome.set_visible(false);
            browser::move_hwnd(self.tabs_host_hwnd, 0, 0, w_i, h_i);
            if self.active_tab_id != 0 {
                browser::set_controller_bounds(self.active_tab_id, 0, 0, w_i, h_i);
            }
            return;
        }

        let _ = self.chrome.set_visible(true);
        let base_l = self.base_bar_logical();
        let bar_h = (base_l * self.scale_factor)
            .round()
            .max(1.0)
            .min(h_i as f64) as i32;
        let chrome_h = if self.popover_open {
            h_i
        } else if self.find_open {
            ((base_l + CHROME_FIND_EXTRA) * self.scale_factor)
                .round()
                .max(bar_h as f64)
                .min(h_i as f64) as i32
        } else {
            bar_h
        };
        let content_h = (h_i - bar_h).max(0);

        let _ = self.chrome.set_bounds(Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: PhysicalSize::new(w_i as u32, chrome_h as u32).into(),
        });
        browser::move_hwnd(self.tabs_host_hwnd, 0, bar_h, w_i, content_h);
        if self.active_tab_id != 0 {
            browser::set_controller_bounds(self.active_tab_id, 0, 0, w_i, content_h);
        }
    }

    fn sync_overlay_flag(&self) {
        self.overlay_open_flag
            .store(self.popover_open || self.find_open, Ordering::Relaxed);
    }

    fn active_tab(&self) -> Option<&TabState> {
        self.tabs.iter().find(|t| t.id == self.active_tab_id)
    }

    fn active_tab_mut(&mut self) -> Option<&mut TabState> {
        let id = self.active_tab_id;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn tab_by_id_mut(&mut self, tab_id: u64) -> Option<&mut TabState> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)
    }

    fn content_size_px(&self) -> (i32, i32) {
        let w_i = self.win_w.min(i32::MAX as u32) as i32;
        let h_i = self.win_h.min(i32::MAX as u32) as i32;
        if self.is_fullscreen() {
            (w_i, h_i)
        } else {
            let bar_h = (self.base_bar_logical() * self.scale_factor)
                .round()
                .max(1.0)
                .min(h_i as f64) as i32;
            (w_i, (h_i - bar_h).max(0))
        }
    }

    fn push_state(&self, db: &BrowserDb, adblock: &AdblockState, tools: &yt::ToolPaths) {
        let summaries: Vec<TabSummary> = self
            .tabs
            .iter()
            .map(|t| TabSummary {
                id: t.id,
                title: if t.title.is_empty() {
                    "Tab mới".to_string()
                } else {
                    t.title.clone()
                },
                url: t.display_url.clone(),
                favicon_url: t.favicon_url.clone(),
                loading: t.loading,
                audio: t.audio,
                muted: t.muted,
                pinned: t.pinned,
                suspended: t.suspended,
            })
            .collect();

        let (
            can_back,
            can_forward,
            loading,
            display_url,
            current_host,
            bookmarked,
            zoom,
            yt_vid,
            yt_probing,
            yt_info,
        ) = if let Some(t) = self.active_tab() {
            let bm = db.is_bookmarked(&t.url).unwrap_or(false);
            let host = browser::extract_host(&t.url);
            (
                t.can_back,
                t.can_forward,
                t.loading,
                t.display_url.clone(),
                host,
                bm,
                t.zoom,
                t.yt_video_id.clone(),
                t.yt_probing,
                t.yt_info.clone(),
            )
        } else {
            (
                false,
                false,
                false,
                String::new(),
                String::new(),
                false,
                1.0,
                None,
                false,
                None,
            )
        };

        let bookmarks = db.list_bookmarks().unwrap_or_default();
        let site_whitelisted = adblock.is_whitelisted(&current_host);
        let current_dl_dir =
            BrowserDb::resolved_download_dir(&db.load_settings().unwrap_or_default())
                .to_string_lossy()
                .into_owned();

        let payload = json!({
            "type": "state",
            "incognito": self.incognito,
            "tabs": summaries,
            "active_tab_id": self.active_tab_id,
            "can_back": can_back,
            "can_forward": can_forward,
            "loading": loading,
            "display_url": display_url,
            "current_host": current_host,
            "bookmarked": bookmarked,
            "bookmarks_bar_visible": self.bookmarks_bar_visible,
            "bookmarks": bookmarks,
            "adblock_enabled": adblock.enabled.load(Ordering::Relaxed),
            "site_whitelisted": site_whitelisted,
            "ytdlp_available": tools.ytdlp.is_some(),
            "ffmpeg_available": tools.ffmpeg.is_some(),
            "download_dir": current_dl_dir,
            "zoom": zoom,
            "yt_video_id": yt_vid,
            "yt_probing": yt_probing,
            "yt_info": yt_info,
        });
        send_to_chrome(&self.chrome, &payload);

        let base_title = if self.incognito {
            "Chrome Rust (Ẩn danh)"
        } else {
            "Chrome Rust"
        };
        if let Some(t) = self.active_tab() {
            let tt = t.title.trim();
            if tt.is_empty() {
                self.window.set_title(base_title);
            } else {
                self.window.set_title(&format!("{tt} - {base_title}"));
            }
        }
    }

    fn force_close_popovers(&mut self) {
        if self.popover_open {
            self.popover_open = false;
            self.sync_overlay_flag();
            send_to_chrome(&self.chrome, &json!({ "type": "force_close_popovers" }));
            self.apply_layout();
        }
    }

    fn close_all_overlays(&mut self) {
        let changed = self.popover_open || self.find_open;
        if self.popover_open {
            self.popover_open = false;
            send_to_chrome(&self.chrome, &json!({ "type": "force_close_popovers" }));
        }
        if self.find_open {
            self.find_open = false;
            let _ = self
                .chrome
                .evaluate_script("window.__closeOverlays && window.__closeOverlays();");
            if self.active_tab_id != 0 {
                browser::tab_stop_find(self.active_tab_id);
            }
        }
        if changed {
            self.sync_overlay_flag();
            self.apply_layout();
        }
    }

    fn toggle_window_fullscreen(&mut self) {
        if self.win_fullscreen {
            self.win_fullscreen = false;
            self.window.set_fullscreen(None);
        } else {
            self.win_fullscreen = true;
            self.window
                .set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        self.apply_layout();
    }

    fn activate_tab(&mut self, tab_id: u64) {
        if !self.tabs.iter().any(|t| t.id == tab_id) {
            return;
        }
        if self.active_tab_id != tab_id && self.active_tab_id != 0 {
            browser::set_controller_visible(self.active_tab_id, false);
        }
        if self.find_open && self.active_tab_id != 0 && self.active_tab_id != tab_id {
            browser::tab_stop_find(self.active_tab_id);
        }
        self.active_tab_id = tab_id;
        let (cw, ch) = self.content_size_px();
        if let Some(t) = self.active_tab_mut() {
            t.last_active = Instant::now();
            if t.ready {
                if t.suspended {
                    browser::tab_resume(t.id);
                    t.suspended = false;
                }
                browser::set_controller_bounds(t.id, 0, 0, cw, ch);
                browser::set_controller_visible(t.id, true);
                browser::focus_controller(t.id);
            }
        }
    }
}

fn push_downloads_to_all(windows: &HashMap<WindowId, BrowserWindow>, downloads: &[DownloadRecord]) {
    let items: Vec<DownloadView> = downloads.iter().rev().take(20).map(|d| d.to_view()).collect();
    let payload = json!({ "type": "downloads", "items": items });
    for bw in windows.values() {
        send_to_chrome(&bw.chrome, &payload);
    }
}

fn push_state_all(
    windows: &HashMap<WindowId, BrowserWindow>,
    db: &BrowserDb,
    adblock: &AdblockState,
    tools: &yt::ToolPaths,
) {
    for bw in windows.values() {
        bw.push_state(db, adblock, tools);
    }
}

fn push_settings_payload(
    tab_id: u64,
    db: &BrowserDb,
    settings: &BrowserSettings,
    app_data_dir: &Path,
) {
    let def_dir = yt::download_dir().to_string_lossy().into_owned();
    let def_tools = app_data_dir.join("bin").to_string_lossy().into_owned();
    let tools = current_tools(settings, app_data_dir);
    let whitelist = db.list_adblock_whitelist().unwrap_or_default();
    send_to_internal(
        tab_id,
        &json!({
            "type": "settings_data",
            "settings": settings,
            "default_download_dir": def_dir,
            "default_tools_dir": def_tools,
            "tools": {
                "ytdlp": tools.ytdlp.is_some(),
                "ffmpeg": tools.ffmpeg.is_some(),
            },
            "whitelist": whitelist,
        }),
    );
}

fn save_main_session(windows: &HashMap<WindowId, BrowserWindow>, db: &BrowserDb) {
    if let Some(bw) = windows.values().find(|w| !w.incognito) {
        let rows: Vec<(String, String, bool, bool)> = bw
            .tabs
            .iter()
            .map(|t| {
                (
                    t.display_url.clone(),
                    t.title.clone(),
                    t.id == bw.active_tab_id,
                    t.pinned,
                )
            })
            .collect();
        let _ = db.save_session(&rows);
    }
}

#[allow(clippy::too_many_arguments)]
fn create_tab_in_window(
    bw: &mut BrowserWindow,
    window_id: WindowId,
    next_tab_id: &mut u64,
    real_url: String,
    pinned: bool,
    insert_at: Option<usize>,
    activate: bool,
    dl_dir_shared: &Arc<Mutex<PathBuf>>,
    adblock: &Arc<AdblockState>,
    proxy: &EventLoopProxy<BrowserEvent>,
) -> u64 {
    *next_tab_id = next_tab_id.wrapping_add(1).max(1);
    let tab_id = *next_tab_id;
    let display_url = browser::real_to_display_url(&real_url);

    let tab = TabState {
        id: tab_id,
        url: real_url.clone(),
        display_url,
        title: if real_url == browser::NEWTAB_URL {
            "Tab mới".to_string()
        } else {
            String::new()
        },
        favicon_url: String::new(),
        ready: false,
        pending_url: Some(real_url),
        loading: true,
        can_back: false,
        can_forward: false,
        audio: false,
        muted: false,
        pinned,
        suspended: false,
        zoom: 1.0,
        last_zoom_host: String::new(),
        last_active: Instant::now(),
        yt_video_id: None,
        yt_probing: false,
        yt_info: None,
        yt_probe_seq: 0,
        yt_probe_cancel: None,
    };

    if let Some(pos) = insert_at {
        let pinned_cnt = bw.tabs.iter().filter(|t| t.pinned).count();
        let clamped = if pinned {
            pos.min(pinned_cnt)
        } else {
            pos.max(pinned_cnt).min(bw.tabs.len())
        };
        bw.tabs.insert(clamped, tab);
    } else if pinned {
        let pinned_cnt = bw.tabs.iter().filter(|t| t.pinned).count();
        bw.tabs.insert(pinned_cnt, tab);
    } else {
        bw.tabs.push(tab);
    }

    if activate || bw.active_tab_id == 0 {
        bw.activate_tab(tab_id);
    }

    browser::spawn_tab_controller(
        bw.tabs_host_hwnd,
        window_id,
        tab_id,
        bw.incognito,
        bw.overlay_open_flag.clone(),
        dl_dir_shared.clone(),
        adblock.clone(),
        proxy.clone(),
    );
    tab_id
}

#[allow(clippy::too_many_arguments)]
fn create_browser_window(
    target: &EventLoopWindowTarget<BrowserEvent>,
    incognito: bool,
    startup_urls: Vec<(String, bool)>,
    active_idx: usize,
    next_tab_id: &mut u64,
    dl_dir_shared: &Arc<Mutex<PathBuf>>,
    adblock: &Arc<AdblockState>,
    settings: &BrowserSettings,
    tools: &yt::ToolPaths,
    downloads: &[DownloadRecord],
    proxy: &EventLoopProxy<BrowserEvent>,
    db: &BrowserDb,
) -> (WindowId, BrowserWindow) {
    let title = if incognito {
        "Chrome Rust (Ẩn danh)"
    } else {
        "Chrome Rust"
    };
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(1280.0, 820.0))
        .with_min_inner_size(LogicalSize::new(720.0, 480.0))
        .with_theme(Some(WindowTheme::Dark))
        .build(target)
        .expect("failed to create browser window");

    let window_id = window.id();
    let init_size = window.inner_size();
    let scale_factor = window.scale_factor();
    let win_w = init_size.width;
    let win_h = init_size.height;
    let bm_visible = settings.bookmarks_bar_visible;
    let base_l = CHROME_BASE_HEIGHT
        + if bm_visible {
            CHROME_BM_BAR_EXTRA
        } else {
            0.0
        };
    let bar_h = (base_l * scale_factor)
        .round()
        .max(1.0)
        .min(win_h as f64) as i32;

    let tabs_host_hwnd = browser::create_tabs_host_hwnd(
        window.hwnd(),
        0,
        bar_h,
        win_w as i32,
        (win_h as i32 - bar_h).max(0),
    )
    .expect("failed to create tabs host hwnd");

    let env = browser::shared_environment().expect("missing shared WebView2 environment");
    let ipc_proxy = proxy.clone();
    let chrome = WebViewBuilder::new()
        .with_environment(env)
        .with_bounds(Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: PhysicalSize::new(win_w, bar_h as u32).into(),
        })
        .with_transparent(true)
        .with_theme(WebTheme::Dark)
        .with_default_context_menus(false)
        .with_html(CHROME_HTML)
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(BrowserEvent::ChromeIpc {
                window_id,
                raw: req.body().to_string(),
            });
        })
        .build_as_child(&window)
        .expect("failed to build chrome webview");

    let mut bw = BrowserWindow {
        window,
        tabs_host_hwnd,
        chrome,
        incognito,
        tabs: Vec::new(),
        active_tab_id: 0,
        closed_tabs: ClosedTabStack::default(),
        bookmarks_bar_visible: bm_visible,
        popover_open: false,
        find_open: false,
        overlay_open_flag: Arc::new(AtomicBool::new(false)),
        html_fullscreen: false,
        win_fullscreen: false,
        scale_factor,
        win_w,
        win_h,
    };

    let urls = if startup_urls.is_empty() {
        vec![(browser::NEWTAB_URL.to_string(), false)]
    } else {
        startup_urls
    };
    let clamped_active = active_idx.min(urls.len() - 1);
    for (i, (u, pin)) in urls.into_iter().enumerate() {
        create_tab_in_window(
            &mut bw,
            window_id,
            next_tab_id,
            u,
            pin,
            None,
            i == clamped_active,
            dl_dir_shared,
            adblock,
            proxy,
        );
    }

    bw.apply_layout();
    bw.push_state(db, adblock, tools);
    let items: Vec<DownloadView> = downloads.iter().rev().take(20).map(|d| d.to_view()).collect();
    send_to_chrome(&bw.chrome, &json!({ "type": "downloads", "items": items }));
    (window_id, bw)
}

#[allow(clippy::too_many_arguments)]
fn update_yt_probe_for_tab(
    tab: &mut TabState,
    url: &str,
    force: bool,
    tools: &yt::ToolPaths,
    cache: &yt::ProbeCache,
    runtime: &Arc<tokio::runtime::Runtime>,
    http_client: &reqwest::Client,
    proxy: &EventLoopProxy<BrowserEvent>,
) {
    let new_vid = yt::extract_video_id(url);
    if !force && new_vid == tab.yt_video_id {
        return;
    }
    if let Some(tok) = tab.yt_probe_cancel.take() {
        tok.cancel();
    }
    tab.yt_probe_seq = tab.yt_probe_seq.wrapping_add(1);
    tab.yt_video_id = new_vid.clone();
    tab.yt_info = None;

    match new_vid {
        None => {
            tab.yt_probing = false;
        }
        Some(vid) => {
            tab.yt_probing = true;
            let tab_id = tab.id;
            let seq = tab.yt_probe_seq;
            let cancel = CancellationToken::new();
            tab.yt_probe_cancel = Some(cancel.clone());
            let client = http_client.clone();
            let tools_c = tools.clone();
            let cache_c = cache.clone();
            let proxy = proxy.clone();
            runtime.spawn(async move {
                let res = tokio::select! {
                    _ = cancel.cancelled() => None,
                    info = yt::probe_video_hybrid(&client, &vid, &tools_c, &cache_c, cancel.clone()) => Some(info),
                };
                if let Some(info) = res {
                    let _ = proxy.send_event(BrowserEvent::YtProbeDone { tab_id, seq, info });
                }
            });
        }
    }
}

fn apply_domain_zoom_if_needed(tab: &mut TabState, db: &BrowserDb) {
    if !tab.ready || browser::is_internal_origin(&tab.url) {
        return;
    }
    let host = browser::extract_host(&tab.url);
    if host.is_empty() || host == tab.last_zoom_host {
        return;
    }
    tab.last_zoom_host = host.clone();
    let z = db.get_domain_zoom(&host).ok().flatten().unwrap_or(1.0);
    if (tab.zoom - z).abs() > 0.005 {
        tab.zoom = z;
        browser::tab_set_zoom(tab.id, z);
    }
}

fn close_tab_in_window(
    bw: &mut BrowserWindow,
    tab_id: u64,
    db: &BrowserDb,
    adblock: &AdblockState,
    tools: &yt::ToolPaths,
) -> bool {
    let Some(idx) = bw.tabs.iter().position(|t| t.id == tab_id) else {
        return false;
    };
    let removed = bw.tabs.remove(idx);
    if let Some(tok) = removed.yt_probe_cancel {
        tok.cancel();
    }
    if !bw.incognito && !removed.display_url.is_empty() {
        bw.closed_tabs.push(removed.display_url, removed.title);
    }
    browser::close_controller(removed.id);

    if bw.tabs.is_empty() {
        return true;
    }

    if bw.active_tab_id == tab_id {
        let next_idx = idx.min(bw.tabs.len() - 1);
        let new_active = bw.tabs[next_idx].id;
        bw.active_tab_id = 0;
        bw.activate_tab(new_active);
    }
    bw.push_state(db, adblock, tools);
    false
}

#[allow(clippy::too_many_arguments)]
fn spawn_retry_job(
    job: RetryJob,
    tools: &yt::ToolPaths,
    out_dir: PathBuf,
    db: &BrowserDb,
    downloads: &mut Vec<DownloadRecord>,
    windows: &HashMap<WindowId, BrowserWindow>,
    yt_dl_seq: &mut u64,
    runtime: &Arc<tokio::runtime::Runtime>,
    http_client: &reqwest::Client,
    proxy: &EventLoopProxy<BrowserEvent>,
) {
    *yt_dl_seq = yt_dl_seq.wrapping_add(1);
    let seq = *yt_dl_seq;
    let cancel = CancellationToken::new();

    let (kind, filename, watch_url, size_hint) = match &job {
        RetryJob::YtVideo {
            video_id,
            title,
            stream,
        } => (
            "video",
            format!("{}.{}", yt::sanitize_filename(title), stream.ext),
            format!("https://www.youtube.com/watch?v={video_id}"),
            stream.size_bytes,
        ),
        RetryJob::YtAudio {
            video_id,
            title,
            stream,
        } => (
            "audio",
            format!("{}.{}", yt::sanitize_filename(title), stream.ext),
            format!("https://www.youtube.com/watch?v={video_id}"),
            stream.size_bytes,
        ),
        RetryJob::YtThumb {
            video_id,
            title,
            as_png,
            ..
        } => (
            "thumbnail",
            format!(
                "{}_thumbnail.{}",
                yt::sanitize_filename(title),
                if *as_png { "png" } else { "jpg" }
            ),
            format!("https://www.youtube.com/watch?v={video_id}"),
            None,
        ),
    };

    let dl_id = db
        .insert_download(
            kind,
            &filename,
            "",
            &watch_url,
            size_hint.map(|b| b as i64),
            "downloading",
        )
        .unwrap_or(seq as i64);

    downloads.push(DownloadRecord {
        id: dl_id,
        kind: kind.to_string(),
        dl_slot: None,
        yt_cancel: Some(cancel.clone()),
        yt_seq: Some(seq),
        retry: Some(job.clone()),
        filename,
        path: String::new(),
        state: "downloading".to_string(),
        downloaded_bytes: 0,
        total_bytes: size_hint,
        size_bytes: size_hint,
        percent: Some(0.0),
        speed_bps: None,
        eta: None,
        message: None,
    });
    if downloads.len() > MAX_ACTIVE_DL_MEMORY {
        downloads.remove(0);
    }
    push_downloads_to_all(windows, downloads);

    let client = http_client.clone();
    let tools_c = tools.clone();
    let proxy = proxy.clone();
    runtime.spawn(async move {
        match job {
            RetryJob::YtVideo {
                video_id,
                title,
                stream,
            } => {
                yt::download_video_or_audio(
                    &client,
                    &tools_c,
                    &video_id,
                    &title,
                    "video",
                    &stream.id,
                    &stream.format_selector,
                    &stream.ext,
                    stream.size_bytes,
                    stream.direct_url.as_deref(),
                    stream.user_agent.as_deref(),
                    stream.use_ytdlp,
                    false,
                    &out_dir,
                    cancel,
                    |progress| {
                        let _ = proxy.send_event(BrowserEvent::YtDownloadUpdate {
                            dl_id,
                            seq,
                            progress,
                        });
                    },
                )
                .await;
            }
            RetryJob::YtAudio {
                video_id,
                title,
                stream,
            } => {
                yt::download_video_or_audio(
                    &client,
                    &tools_c,
                    &video_id,
                    &title,
                    "audio",
                    &stream.id,
                    &stream.format_selector,
                    &stream.ext,
                    stream.size_bytes,
                    stream.direct_url.as_deref(),
                    stream.user_agent.as_deref(),
                    stream.use_ytdlp,
                    stream.convert_mp3,
                    &out_dir,
                    cancel,
                    |progress| {
                        let _ = proxy.send_event(BrowserEvent::YtDownloadUpdate {
                            dl_id,
                            seq,
                            progress,
                        });
                    },
                )
                .await;
            }
            RetryJob::YtThumb {
                video_id,
                title,
                thumb_url,
                as_png,
            } => {
                yt::download_thumbnail_to_dir(
                    &client,
                    &video_id,
                    &title,
                    &thumb_url,
                    &out_dir,
                    as_png,
                    tools_c.ffmpeg.as_deref(),
                    cancel,
                    |progress| {
                        let _ = proxy.send_event(BrowserEvent::YtDownloadUpdate {
                            dl_id,
                            seq,
                            progress,
                        });
                    },
                )
                .await;
            }
        }
    });
}

fn spawn_install_tools(
    settings: &BrowserSettings,
    app_data_dir: &Path,
    installing_flag: &Arc<AtomicBool>,
    runtime: &Arc<tokio::runtime::Runtime>,
    http_client: &reqwest::Client,
    proxy: &EventLoopProxy<BrowserEvent>,
) {
    if installing_flag.swap(true, Ordering::SeqCst) {
        return;
    }
    let target_dir = BrowserDb::resolved_tools_dir(settings, app_data_dir);
    let existing = current_tools(settings, app_data_dir);
    let client = http_client.clone();
    let proxy = proxy.clone();
    let flag = installing_flag.clone();
    let cancel = CancellationToken::new();

    runtime.spawn(async move {
        yt::install_tools(&client, &target_dir, &existing, cancel, |progress| {
            let _ = proxy.send_event(BrowserEvent::ToolInstallUpdate { progress });
        })
        .await;
        flag.store(false, Ordering::SeqCst);
    });
}

fn main() {
    let cli = parse_cli();

    let local_data = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    let legacy_dir = local_data.join("rust-yt-browser");
    let app_data_dir = local_data.join("chrome-rust");

    // Safe one-time non-destructive migration (copy-only; NEVER deletes legacy_dir).
    let mig = db::migrate_legacy_data(&legacy_dir, &app_data_dir);
    append_smoke_log(
        cli.smoke_log.as_ref(),
        &format!(
            "MIGRATE|db={}|profile={}|copied={}|skipped={}",
            mig.copied_db, mig.copied_profile, mig.files_copied, mig.files_skipped
        ),
    );

    let profile_dir = app_data_dir.join("webview2");
    let db_path = app_data_dir.join("browser.db");

    let db = BrowserDb::open(&db_path).expect("failed to open browser.db");
    let mut settings = db.load_settings().unwrap_or_default();
    let dl_dir_shared = Arc::new(Mutex::new(BrowserDb::resolved_download_dir(&settings)));
    let adblock = Arc::new(AdblockState::new(
        settings.adblock_enabled,
        db.list_adblock_whitelist().unwrap_or_default(),
    ));
    let probe_cache = yt::new_probe_cache();
    let tool_installing = Arc::new(AtomicBool::new(false));

    let event_loop = EventLoopBuilder::<BrowserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    browser::init_shared_environment(&profile_dir)
        .expect("failed to initialize WebView2 environment");

    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("failed to create tokio runtime"),
    );
    let http_client = yt::build_client().expect("failed to build HTTP client");

    let tick_proxy = proxy.clone();
    runtime.spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        interval.tick().await;
        loop {
            interval.tick().await;
            if tick_proxy.send_event(BrowserEvent::SleepTick).is_err() {
                break;
            }
        }
    });

    let mut windows: HashMap<WindowId, BrowserWindow> = HashMap::new();
    let mut popups: HashMap<WindowId, PopupWindow> = HashMap::new();
    let mut downloads: Vec<DownloadRecord> = Vec::new();
    let mut next_tab_id: u64 = 0;
    let mut yt_dl_seq: u64 = 0;
    let mut pending_initial: Option<(Vec<(String, bool)>, usize)> = {
        let saved = db.load_session().unwrap_or_default();
        Some(browser::decide_startup_urls(
            &settings, &saved, false, &cli.urls,
        ))
    };

    let smoke_log = cli.smoke_log.clone();

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;

        let tools = current_tools(&settings, &app_data_dir);

        if let Some((urls, active_idx)) = pending_initial.take() {
            let (wid, bw) = create_browser_window(
                target,
                false,
                urls,
                active_idx,
                &mut next_tab_id,
                &dl_dir_shared,
                &adblock,
                &settings,
                &tools,
                &downloads,
                &proxy,
                &db,
            );
            windows.insert(wid, bw);
        }

        match event {
            Event::WindowEvent {
                window_id,
                event: win_event,
                ..
            } => {
                if let Some(pw) = popups.get(&window_id) {
                    match win_event {
                        WindowEvent::Resized(sz) => {
                            let slot = browser::popup_controller_slot(pw.deferral_slot);
                            browser::set_controller_bounds(
                                slot,
                                0,
                                0,
                                sz.width as i32,
                                sz.height as i32,
                            );
                        }
                        WindowEvent::Moved(_) => {
                            let slot = browser::popup_controller_slot(pw.deferral_slot);
                            browser::notify_parent_moved(slot);
                        }
                        WindowEvent::CloseRequested => {
                            let slot = browser::popup_controller_slot(pw.deferral_slot);
                            browser::close_controller(slot);
                            popups.remove(&window_id);
                        }
                        _ => {}
                    }
                    return;
                }

                match win_event {
                    WindowEvent::Resized(sz) => {
                        if let Some(bw) = windows.get_mut(&window_id) {
                            bw.win_w = sz.width;
                            bw.win_h = sz.height;
                            bw.apply_layout();
                        }
                    }
                    WindowEvent::ScaleFactorChanged {
                        scale_factor,
                        new_inner_size,
                    } => {
                        if let Some(bw) = windows.get_mut(&window_id) {
                            bw.scale_factor = scale_factor;
                            bw.win_w = new_inner_size.width;
                            bw.win_h = new_inner_size.height;
                            bw.apply_layout();
                        }
                    }
                    WindowEvent::Moved(_) => {
                        if let Some(bw) = windows.get(&window_id) {
                            if bw.active_tab_id != 0 {
                                browser::notify_parent_moved(bw.active_tab_id);
                            }
                        }
                    }
                    WindowEvent::Focused(false) => {
                        if let Some(bw) = windows.get_mut(&window_id) {
                            bw.force_close_popovers();
                        }
                    }
                    WindowEvent::CloseRequested => {
                        if let Some(bw) = windows.get(&window_id) {
                            if !bw.incognito {
                                save_main_session(&windows, &db);
                            }
                        }
                        if let Some(bw) = windows.remove(&window_id) {
                            for t in bw.tabs {
                                if let Some(tok) = t.yt_probe_cancel {
                                    tok.cancel();
                                }
                                browser::close_controller(t.id);
                            }
                            drop(bw.chrome);
                            drop(bw.window);
                        }
                        if windows.is_empty() {
                            for d in &downloads {
                                if let Some(tok) = &d.yt_cancel {
                                    tok.cancel();
                                }
                            }
                            for (_, pw) in popups.drain() {
                                browser::close_controller(browser::popup_controller_slot(
                                    pw.deferral_slot,
                                ));
                                drop(pw.window);
                            }
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                    _ => {}
                }
            }
            Event::UserEvent(ev) => match ev {
                BrowserEvent::TabReady {
                    window_id,
                    tab_id,
                    ok,
                } => {
                    if !ok {
                        return;
                    }
                    if let Some(bw) = windows.get_mut(&window_id) {
                        let is_active = bw.active_tab_id == tab_id;
                        let (cw, ch) = bw.content_size_px();
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.ready = true;
                            if is_active {
                                browser::set_controller_bounds(tab_id, 0, 0, cw, ch);
                                browser::set_controller_visible(tab_id, true);
                                browser::focus_controller(tab_id);
                            } else {
                                browser::set_controller_visible(tab_id, false);
                            }
                            if let Some(pending) = t.pending_url.take() {
                                browser::tab_navigate(tab_id, &pending);
                            }
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                }
                BrowserEvent::PopupReady {
                    popup_window_id,
                    deferral_slot,
                    ok,
                } => {
                    if !ok {
                        popups.remove(&popup_window_id);
                        return;
                    }
                    if let Some(pw) = popups.get(&popup_window_id) {
                        let sz = pw.window.inner_size();
                        let slot = browser::popup_controller_slot(deferral_slot);
                        browser::set_controller_bounds(
                            slot,
                            0,
                            0,
                            sz.width as i32,
                            sz.height as i32,
                        );
                        browser::set_controller_visible(slot, true);
                        browser::focus_controller(slot);
                    }
                }
                BrowserEvent::PopupTitleChanged {
                    popup_window_id,
                    title,
                } => {
                    if let Some(pw) = popups.get(&popup_window_id) {
                        let t = title.trim();
                        pw.window.set_title(if t.is_empty() { "Đăng nhập" } else { t });
                    }
                }
                BrowserEvent::ClosePopupWindow(popup_window_id) => {
                    if let Some(pw) = popups.remove(&popup_window_id) {
                        browser::close_controller(browser::popup_controller_slot(pw.deferral_slot));
                        drop(pw.window);
                    }
                }
                BrowserEvent::OAuthPopupRequested {
                    parent_window_id: _,
                    deferral_slot,
                    url,
                    width,
                    height,
                    left,
                    top,
                    in_private,
                } => {
                    let w = width.unwrap_or(520) as f64;
                    let h = height.unwrap_or(660) as f64;
                    let popup_title = if url.is_empty() {
                        "Đăng nhập - Chrome Rust".to_string()
                    } else {
                        let host = browser::extract_host(&url);
                        if host.is_empty() {
                            "Đăng nhập - Chrome Rust".to_string()
                        } else {
                            format!("Đăng nhập - {host}")
                        }
                    };
                    let mut wb = WindowBuilder::new()
                        .with_title(&popup_title)
                        .with_inner_size(LogicalSize::new(w, h))
                        .with_theme(Some(WindowTheme::Dark));
                    if let (Some(lx), Some(ty)) = (left, top) {
                        wb = wb.with_position(LogicalPosition::new(lx as f64, ty as f64));
                    }
                    match wb.build(target) {
                        Ok(win) => {
                            let pid = win.id();
                            let hwnd = win.hwnd();
                            popups.insert(
                                pid,
                                PopupWindow {
                                    window: win,
                                    deferral_slot,
                                },
                            );
                            browser::spawn_popup_controller(
                                hwnd,
                                pid,
                                deferral_slot,
                                in_private,
                                proxy.clone(),
                            );
                        }
                        Err(_) => browser::complete_pending_window(deferral_slot, None),
                    }
                }
                BrowserEvent::OpenNewTab {
                    window_id,
                    url,
                    activate,
                } => {
                    let target_wid = if windows.contains_key(&window_id) {
                        Some(window_id)
                    } else {
                        windows.keys().next().copied()
                    };
                    if let Some(wid) = target_wid {
                        if let Some(bw) = windows.get_mut(&wid) {
                            create_tab_in_window(
                                bw,
                                wid,
                                &mut next_tab_id,
                                url,
                                false,
                                None,
                                activate,
                                &dl_dir_shared,
                                &adblock,
                                &proxy,
                            );
                            bw.push_state(&db, &adblock, &tools);
                        }
                    }
                }
                BrowserEvent::ContextMenuAction {
                    window_id,
                    tab_id: _,
                    action,
                    payload,
                } => match action.as_str() {
                    "search_selection" => {
                        let url = browser::resolve_omnibox_input(&payload, &settings.search_engine);
                        if let Some(bw) = windows.get_mut(&window_id) {
                            create_tab_in_window(
                                bw,
                                window_id,
                                &mut next_tab_id,
                                url,
                                false,
                                None,
                                true,
                                &dl_dir_shared,
                                &adblock,
                                &proxy,
                            );
                            bw.push_state(&db, &adblock, &tools);
                        }
                    }
                    "open_link_tab" => {
                        if let Some(bw) = windows.get_mut(&window_id) {
                            create_tab_in_window(
                                bw,
                                window_id,
                                &mut next_tab_id,
                                payload,
                                false,
                                None,
                                true,
                                &dl_dir_shared,
                                &adblock,
                                &proxy,
                            );
                            bw.push_state(&db, &adblock, &tools);
                        }
                    }
                    "open_link_window" | "open_link_incognito" => {
                        let inc = action == "open_link_incognito";
                        let (wid, bw) = create_browser_window(
                            target,
                            inc,
                            vec![(payload, false)],
                            0,
                            &mut next_tab_id,
                            &dl_dir_shared,
                            &adblock,
                            &settings,
                            &tools,
                            &downloads,
                            &proxy,
                            &db,
                        );
                        windows.insert(wid, bw);
                    }
                    "copy_text" => {
                        let hwnd = windows.get(&window_id).map(|b| b.window.hwnd()).unwrap_or(0);
                        copy_text_to_clipboard(&payload, hwnd);
                    }
                    "save_image" => {
                        let out_dir = dl_dir_shared
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_else(|_| yt::download_dir());
                        let name = payload
                            .rsplit('/')
                            .next()
                            .unwrap_or("image.jpg")
                            .split('?')
                            .next()
                            .unwrap_or("image.jpg")
                            .to_string();
                        let stem = Path::new(&name)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("image");
                        let ext = Path::new(&name)
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("jpg");
                        let job = RetryJob::YtThumb {
                            video_id: String::new(),
                            title: stem.to_string(),
                            thumb_url: payload,
                            as_png: ext.eq_ignore_ascii_case("png"),
                        };
                        spawn_retry_job(
                            job,
                            &tools,
                            out_dir,
                            &db,
                            &mut downloads,
                            &windows,
                            &mut yt_dl_seq,
                            &runtime,
                            &http_client,
                            &proxy,
                        );
                        if let Some(bw) = windows.get(&window_id) {
                            send_to_chrome(&bw.chrome, &json!({ "type": "open_downloads_pop" }));
                        }
                    }
                    "open_yt_popover" => {
                        if let Some(bw) = windows.get(&window_id) {
                            send_to_chrome(&bw.chrome, &json!({ "type": "open_yt_pop" }));
                        }
                    }
                    _ => {}
                },
                BrowserEvent::TabNavStarting {
                    window_id,
                    tab_id,
                    url,
                } => {
                    if let Some(bw) = windows.get_mut(&window_id) {
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.loading = true;
                            t.url = url.clone();
                            t.display_url = browser::real_to_display_url(&url);
                            apply_domain_zoom_if_needed(t, &db);
                            update_yt_probe_for_tab(
                                t,
                                &url,
                                false,
                                &tools,
                                &probe_cache,
                                &runtime,
                                &http_client,
                                &proxy,
                            );
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                }
                BrowserEvent::TabSourceChanged {
                    window_id,
                    tab_id,
                    url,
                } => {
                    if let Some(bw) = windows.get_mut(&window_id) {
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.url = url.clone();
                            t.display_url = browser::real_to_display_url(&url);
                            apply_domain_zoom_if_needed(t, &db);
                            update_yt_probe_for_tab(
                                t,
                                &url,
                                false,
                                &tools,
                                &probe_cache,
                                &runtime,
                                &http_client,
                                &proxy,
                            );
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                }
                BrowserEvent::TabNavCompleted {
                    window_id,
                    tab_id,
                    url,
                    success,
                } => {
                    let mut log_line = None;
                    if let Some(bw) = windows.get_mut(&window_id) {
                        let incognito = bw.incognito;
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.loading = false;
                            if !url.is_empty() {
                                t.url = url.clone();
                                t.display_url = browser::real_to_display_url(&url);
                                apply_domain_zoom_if_needed(t, &db);
                                update_yt_probe_for_tab(
                                    t,
                                    &url,
                                    false,
                                    &tools,
                                    &probe_cache,
                                    &runtime,
                                    &http_client,
                                    &proxy,
                                );
                            }
                            if !incognito && success {
                                let _ = db.record_visit(&t.url, &t.title);
                            }
                            log_line = Some(format!(
                                "NAV_DONE|{}|{}|{}|{}",
                                tab_id, success, t.display_url, t.title
                            ));
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                    if let Some(line) = log_line {
                        append_smoke_log(smoke_log.as_ref(), &line);
                    }
                }
                BrowserEvent::TabHistoryChanged {
                    window_id,
                    tab_id,
                    can_back,
                    can_forward,
                } => {
                    if let Some(bw) = windows.get_mut(&window_id) {
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.can_back = can_back;
                            t.can_forward = can_forward;
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                }
                BrowserEvent::TabTitleChanged {
                    window_id,
                    tab_id,
                    title,
                } => {
                    if let Some(bw) = windows.get_mut(&window_id) {
                        let incognito = bw.incognito;
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.title = title.clone();
                            if !incognito {
                                let _ = db.record_visit(&t.url, &title);
                            }
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                }
                BrowserEvent::TabFaviconChanged {
                    window_id,
                    tab_id,
                    favicon_url,
                } => {
                    if let Some(bw) = windows.get_mut(&window_id) {
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.favicon_url = favicon_url;
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                }
                BrowserEvent::TabAudioChanged {
                    window_id,
                    tab_id,
                    playing,
                } => {
                    if let Some(bw) = windows.get_mut(&window_id) {
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.audio = playing;
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                }
                BrowserEvent::TabMutedChanged {
                    window_id,
                    tab_id,
                    muted,
                } => {
                    if let Some(bw) = windows.get_mut(&window_id) {
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            t.muted = muted;
                        }
                        bw.push_state(&db, &adblock, &tools);
                    }
                }
                BrowserEvent::TabFullscreenChanged {
                    window_id,
                    tab_id,
                    fullscreen,
                } => {
                    if let Some(bw) = windows.get_mut(&window_id) {
                        if bw.active_tab_id == tab_id {
                            bw.html_fullscreen = fullscreen;
                            if fullscreen {
                                bw.window
                                    .set_fullscreen(Some(Fullscreen::Borderless(None)));
                            } else if !bw.win_fullscreen {
                                bw.window.set_fullscreen(None);
                            }
                            bw.apply_layout();
                        }
                    }
                }
                BrowserEvent::TabCloseRequested { window_id, tab_id } => {
                    let close_win = windows
                        .get_mut(&window_id)
                        .map(|bw| close_tab_in_window(bw, tab_id, &db, &adblock, &tools))
                        .unwrap_or(false);
                    if close_win {
                        if let Some(bw) = windows.remove(&window_id) {
                            drop(bw.chrome);
                            drop(bw.window);
                        }
                        if windows.is_empty() {
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                }
                BrowserEvent::FindUpdated {
                    window_id,
                    tab_id,
                    active_index,
                    match_count,
                } => {
                    if let Some(bw) = windows.get(&window_id) {
                        if bw.active_tab_id == tab_id {
                            send_to_chrome(
                                &bw.chrome,
                                &json!({
                                    "type": "find_result",
                                    "active_index": active_index,
                                    "match_count": match_count
                                }),
                            );
                        }
                    }
                }
                BrowserEvent::TabSuspendResult {
                    window_id,
                    tab_id,
                    suspended,
                } => {
                    if suspended {
                        if let Some(bw) = windows.get_mut(&window_id) {
                            if bw.active_tab_id != tab_id {
                                if let Some(t) = bw.tab_by_id_mut(tab_id) {
                                    t.suspended = true;
                                }
                                bw.push_state(&db, &adblock, &tools);
                            }
                        }
                    }
                }
                BrowserEvent::BrowsingDataCleared { window_id, kind } => {
                    if let Some(bw) = windows.get(&window_id) {
                        let label = match kind.as_str() {
                            "cache" => "Đã xóa cache.",
                            "cookies" => "Đã xóa cookie.",
                            _ => "Đã xóa dữ liệu duyệt web đã chọn.",
                        };
                        if bw.active_tab_id != 0 {
                            send_to_internal(
                                bw.active_tab_id,
                                &json!({ "type": "status", "text": label }),
                            );
                        }
                    }
                }
                BrowserEvent::DomainCookiesCleared {
                    window_id,
                    domain,
                    count,
                } => {
                    append_smoke_log(
                        smoke_log.as_ref(),
                        &format!("COOKIE_CLEAR|{domain}|{count}"),
                    );
                    if let Some(bw) = windows.get(&window_id) {
                        if bw.active_tab_id != 0 {
                            browser::tab_reload(bw.active_tab_id);
                        }
                    }
                }
                BrowserEvent::SleepTick => {
                    if settings.tab_sleep_minutes == 0 {
                        return;
                    }
                    let threshold = Duration::from_secs(settings.tab_sleep_minutes as u64 * 60);
                    for (&wid, bw) in &windows {
                        for t in &bw.tabs {
                            if t.id != bw.active_tab_id
                                && !t.pinned
                                && t.ready
                                && !t.suspended
                                && !t.audio
                                && !browser::is_auth_domain(&t.url)
                                && !browser::is_internal_origin(&t.url)
                                && t.last_active.elapsed() >= threshold
                            {
                                browser::tab_try_suspend(t.id, wid, t.id, proxy.clone());
                            }
                        }
                    }
                }
                BrowserEvent::YtProbeDone { tab_id, seq, info } => {
                    for bw in windows.values_mut() {
                        if let Some(t) = bw.tab_by_id_mut(tab_id) {
                            if t.yt_probe_seq == seq {
                                t.yt_probe_cancel = None;
                                t.yt_probing = false;
                                t.yt_info = Some(info.clone());
                                bw.push_state(&db, &adblock, &tools);
                            }
                            break;
                        }
                    }
                }
                BrowserEvent::ToolInstallUpdate { progress } => {
                    let payload = json!({ "type": "tool_install", "progress": progress });
                    for bw in windows.values() {
                        send_to_chrome(&bw.chrome, &payload);
                        for t in &bw.tabs {
                            if browser::is_internal_origin(&t.url) {
                                send_to_internal(t.id, &payload);
                            }
                        }
                    }
                    if progress.state == "done" {
                        yt::clear_probe_cache(&probe_cache);
                        let refreshed = current_tools(&settings, &app_data_dir);
                        for bw in windows.values_mut() {
                            for t in &mut bw.tabs {
                                if t.yt_video_id.is_some() {
                                    let u = t.url.clone();
                                    update_yt_probe_for_tab(
                                        t,
                                        &u,
                                        true,
                                        &refreshed,
                                        &probe_cache,
                                        &runtime,
                                        &http_client,
                                        &proxy,
                                    );
                                }
                            }
                            bw.push_state(&db, &adblock, &refreshed);
                        }
                    }
                }
                BrowserEvent::WebDownloadStarted {
                    window_id,
                    dl_slot,
                    url,
                    filename,
                    path,
                    total_bytes,
                } => {
                    if let Some(parent) = Path::new(&path).parent() {
                        if !shell_io::is_onedrive_path(parent) {
                            settings.download_dir = parent.to_string_lossy().into_owned();
                            let _ = db.save_settings(&settings);
                            if let Ok(mut g) = dl_dir_shared.lock() {
                                *g = parent.to_path_buf();
                            }
                        }
                    }
                    let db_id = db
                        .insert_download(
                            "web",
                            &filename,
                            &path,
                            &url,
                            total_bytes.map(|b| b as i64),
                            "downloading",
                        )
                        .unwrap_or(0);
                    downloads.push(DownloadRecord {
                        id: db_id,
                        kind: "web".to_string(),
                        dl_slot: Some(dl_slot),
                        yt_cancel: None,
                        yt_seq: None,
                        retry: None,
                        filename,
                        path,
                        state: "downloading".to_string(),
                        downloaded_bytes: 0,
                        total_bytes,
                        size_bytes: total_bytes,
                        percent: Some(0.0),
                        speed_bps: None,
                        eta: None,
                        message: None,
                    });
                    if downloads.len() > MAX_ACTIVE_DL_MEMORY {
                        downloads.remove(0);
                    }
                    push_downloads_to_all(&windows, &downloads);
                    if let Some(bw) = windows.get(&window_id) {
                        send_to_chrome(&bw.chrome, &json!({ "type": "open_downloads_pop" }));
                    }
                }
                BrowserEvent::WebDownloadProgress {
                    dl_slot,
                    state,
                    downloaded_bytes,
                    total_bytes,
                    path,
                } => {
                    if let Some(rec) = downloads.iter_mut().find(|d| d.dl_slot == Some(dl_slot)) {
                        rec.state = state.clone();
                        rec.downloaded_bytes = downloaded_bytes;
                        rec.total_bytes = total_bytes;
                        rec.size_bytes = total_bytes.or(Some(downloaded_bytes));
                        rec.percent = total_bytes.filter(|&t| t > 0).map(|t| {
                            ((downloaded_bytes as f64 / t as f64) * 100.0).clamp(0.0, 100.0) as f32
                        });
                        rec.path = path.clone();
                        if state == "done" || state == "cancelled" {
                            rec.dl_slot = None;
                            let _ = db.update_download(
                                rec.id,
                                &state,
                                rec.size_bytes.map(|b| b as i64),
                                Some(&path),
                            );
                        }
                    }
                    push_downloads_to_all(&windows, &downloads);
                }
                BrowserEvent::YtDownloadUpdate {
                    dl_id,
                    seq,
                    progress,
                } => {
                    if let Some(rec) = downloads
                        .iter_mut()
                        .find(|d| d.id == dl_id && d.yt_seq == Some(seq))
                    {
                        rec.state = progress.state.clone();
                        rec.downloaded_bytes = progress.downloaded_bytes;
                        rec.total_bytes = progress.total_bytes;
                        rec.percent = progress.percent;
                        rec.speed_bps = progress.speed_bps;
                        rec.eta = progress.eta.clone();
                        rec.message = progress.message.clone();
                        if let Some(ref fp) = progress.file_path {
                            rec.path = fp.clone();
                            if let Some(name) = Path::new(fp).file_name().and_then(|s| s.to_str()) {
                                rec.filename = name.to_string();
                            }
                        }
                        if progress.state != "downloading" {
                            rec.yt_cancel = None;
                            rec.size_bytes = Some(progress.downloaded_bytes);
                            let _ = db.update_download(
                                rec.id,
                                &progress.state,
                                Some(progress.downloaded_bytes as i64),
                                progress.file_path.as_deref(),
                            );
                        }
                    }
                    push_downloads_to_all(&windows, &downloads);
                }
                BrowserEvent::Shortcut {
                    window_id,
                    shortcut,
                } => {
                    handle_shortcut(
                        shortcut,
                        window_id,
                        target,
                        &mut windows,
                        &db,
                        &mut settings,
                        &dl_dir_shared,
                        &adblock,
                        &tools,
                        &downloads,
                        &mut next_tab_id,
                        &proxy,
                        control_flow,
                    );
                }
                BrowserEvent::ChromeIpc { window_id, raw } => {
                    let Ok(msg) = serde_json::from_str::<ChromeMsg>(&raw) else {
                        return;
                    };
                    handle_chrome_msg(
                        msg,
                        window_id,
                        target,
                        &mut windows,
                        &db,
                        &mut settings,
                        &app_data_dir,
                        &dl_dir_shared,
                        &adblock,
                        &tools,
                        &tool_installing,
                        &mut downloads,
                        &mut next_tab_id,
                        &mut yt_dl_seq,
                        &runtime,
                        &http_client,
                        &proxy,
                        control_flow,
                    );
                }
                BrowserEvent::InternalPageIpc {
                    window_id,
                    tab_id,
                    raw,
                } => {
                    let Ok(msg) = serde_json::from_str::<InternalMsg>(&raw) else {
                        return;
                    };
                    handle_internal_msg(
                        msg,
                        window_id,
                        tab_id,
                        &mut windows,
                        &db,
                        &mut settings,
                        &app_data_dir,
                        &dl_dir_shared,
                        &adblock,
                        &tools,
                        &tool_installing,
                        &runtime,
                        &http_client,
                        &proxy,
                    );
                }
            },
            _ => {}
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn handle_shortcut(
    shortcut: BrowserShortcut,
    window_id: WindowId,
    target: &EventLoopWindowTarget<BrowserEvent>,
    windows: &mut HashMap<WindowId, BrowserWindow>,
    db: &BrowserDb,
    settings: &mut BrowserSettings,
    dl_dir_shared: &Arc<Mutex<PathBuf>>,
    adblock: &Arc<AdblockState>,
    tools: &yt::ToolPaths,
    downloads: &[DownloadRecord],
    next_tab_id: &mut u64,
    proxy: &EventLoopProxy<BrowserEvent>,
    control_flow: &mut ControlFlow,
) {
    match shortcut {
        BrowserShortcut::NewTab => {
            if let Some(bw) = windows.get_mut(&window_id) {
                create_tab_in_window(
                    bw,
                    window_id,
                    next_tab_id,
                    browser::NEWTAB_URL.to_string(),
                    false,
                    None,
                    true,
                    dl_dir_shared,
                    adblock,
                    proxy,
                );
                bw.push_state(db, adblock, tools);
            }
        }
        BrowserShortcut::CloseTab => {
            let active_id = windows
                .get(&window_id)
                .map(|bw| bw.active_tab_id)
                .unwrap_or(0);
            if active_id != 0 {
                let close_win = windows
                    .get_mut(&window_id)
                    .map(|bw| close_tab_in_window(bw, active_id, db, adblock, tools))
                    .unwrap_or(false);
                if close_win {
                    if let Some(bw) = windows.remove(&window_id) {
                        drop(bw.chrome);
                        drop(bw.window);
                    }
                    if windows.is_empty() {
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }
        }
        BrowserShortcut::ReopenClosedTab => {
            if let Some(bw) = windows.get_mut(&window_id) {
                if let Some(closed) = bw.closed_tabs.pop() {
                    let real = browser::resolve_omnibox_input(&closed.url, &settings.search_engine);
                    let tid = create_tab_in_window(
                        bw,
                        window_id,
                        next_tab_id,
                        real,
                        false,
                        None,
                        true,
                        dl_dir_shared,
                        adblock,
                        proxy,
                    );
                    if !closed.title.is_empty() {
                        if let Some(t) = bw.tab_by_id_mut(tid) {
                            t.title = closed.title;
                        }
                    }
                    bw.push_state(db, adblock, tools);
                }
            }
        }
        BrowserShortcut::NextTab => {
            if let Some(bw) = windows.get_mut(&window_id) {
                if bw.tabs.len() > 1 {
                    let cur = bw
                        .tabs
                        .iter()
                        .position(|t| t.id == bw.active_tab_id)
                        .unwrap_or(0);
                    let next = bw.tabs[(cur + 1) % bw.tabs.len()].id;
                    bw.activate_tab(next);
                    bw.push_state(db, adblock, tools);
                }
            }
        }
        BrowserShortcut::PrevTab => {
            if let Some(bw) = windows.get_mut(&window_id) {
                if bw.tabs.len() > 1 {
                    let cur = bw
                        .tabs
                        .iter()
                        .position(|t| t.id == bw.active_tab_id)
                        .unwrap_or(0);
                    let prev = bw.tabs[(cur + bw.tabs.len() - 1) % bw.tabs.len()].id;
                    bw.activate_tab(prev);
                    bw.push_state(db, adblock, tools);
                }
            }
        }
        BrowserShortcut::SelectTab(idx) => {
            if let Some(bw) = windows.get_mut(&window_id) {
                let target_idx = if idx == 8 {
                    bw.tabs.len().saturating_sub(1)
                } else {
                    idx
                };
                if let Some(tab) = bw.tabs.get(target_idx) {
                    let id = tab.id;
                    bw.activate_tab(id);
                    bw.push_state(db, adblock, tools);
                }
            }
        }
        BrowserShortcut::FocusOmnibox => {
            if let Some(bw) = windows.get(&window_id) {
                let _ = bw.chrome.focus();
                let _ = bw
                    .chrome
                    .evaluate_script("window.__focusUrl && window.__focusUrl();");
            }
        }
        BrowserShortcut::Reload | BrowserShortcut::HardReload => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_reload(bw.active_tab_id);
                }
            }
        }
        BrowserShortcut::GoBack => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_go_back(bw.active_tab_id);
                }
            }
        }
        BrowserShortcut::GoForward => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_go_forward(bw.active_tab_id);
                }
            }
        }
        BrowserShortcut::ToggleBookmark => {
            if let Some(bw) = windows.get(&window_id) {
                if let Some(t) = bw.active_tab() {
                    let _ = db.toggle_bookmark(&t.url, &t.title);
                }
            }
            push_state_all(windows, db, adblock, tools);
        }
        BrowserShortcut::ToggleBookmarksBar => {
            settings.bookmarks_bar_visible = !settings.bookmarks_bar_visible;
            let _ = db.save_settings(settings);
            for bw in windows.values_mut() {
                bw.bookmarks_bar_visible = settings.bookmarks_bar_visible;
                bw.apply_layout();
                bw.push_state(db, adblock, tools);
            }
        }
        BrowserShortcut::OpenHistory => open_internal_tab(
            browser::HISTORY_DISPLAY,
            window_id,
            windows,
            next_tab_id,
            dl_dir_shared,
            adblock,
            tools,
            proxy,
            db,
        ),
        BrowserShortcut::OpenDownloads => open_internal_tab(
            browser::DOWNLOADS_DISPLAY,
            window_id,
            windows,
            next_tab_id,
            dl_dir_shared,
            adblock,
            tools,
            proxy,
            db,
        ),
        BrowserShortcut::OpenBookmarks => open_internal_tab(
            browser::BOOKMARKS_DISPLAY,
            window_id,
            windows,
            next_tab_id,
            dl_dir_shared,
            adblock,
            tools,
            proxy,
            db,
        ),
        BrowserShortcut::OpenDevTools => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_open_devtools(bw.active_tab_id);
                }
            }
        }
        BrowserShortcut::ViewSource => {
            if let Some(bw) = windows.get_mut(&window_id) {
                let src_url = bw
                    .active_tab()
                    .map(|t| t.url.clone())
                    .filter(|u| !u.is_empty() && !u.starts_with("view-source:"));
                if let Some(u) = src_url {
                    create_tab_in_window(
                        bw,
                        window_id,
                        next_tab_id,
                        format!("view-source:{u}"),
                        false,
                        None,
                        true,
                        dl_dir_shared,
                        adblock,
                        proxy,
                    );
                    bw.push_state(db, adblock, tools);
                }
            }
        }
        BrowserShortcut::PrintPage => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_print(bw.active_tab_id);
                }
            }
        }
        BrowserShortcut::SavePage => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_save_as(bw.active_tab_id);
                }
            }
        }
        BrowserShortcut::FindInPage => {
            if let Some(bw) = windows.get_mut(&window_id) {
                bw.find_open = true;
                bw.popover_open = false;
                bw.sync_overlay_flag();
                bw.apply_layout();
                let _ = bw.chrome.focus();
                let _ = bw
                    .chrome
                    .evaluate_script("window.__openFind && window.__openFind();");
            }
        }
        BrowserShortcut::NewWindow => {
            let (wid, bw) = create_browser_window(
                target,
                false,
                vec![(browser::NEWTAB_URL.to_string(), false)],
                0,
                next_tab_id,
                dl_dir_shared,
                adblock,
                settings,
                tools,
                downloads,
                proxy,
                db,
            );
            windows.insert(wid, bw);
        }
        BrowserShortcut::NewIncognitoWindow => {
            let (wid, bw) = create_browser_window(
                target,
                true,
                vec![(browser::NEWTAB_URL.to_string(), false)],
                0,
                next_tab_id,
                dl_dir_shared,
                adblock,
                settings,
                tools,
                downloads,
                proxy,
                db,
            );
            windows.insert(wid, bw);
        }
        BrowserShortcut::ZoomIn => adjust_zoom(windows, window_id, 0.1, db, adblock, tools),
        BrowserShortcut::ZoomOut => adjust_zoom(windows, window_id, -0.1, db, adblock, tools),
        BrowserShortcut::ZoomReset => set_zoom(windows, window_id, 1.0, db, adblock, tools),
        BrowserShortcut::ToggleFullscreen => {
            if let Some(bw) = windows.get_mut(&window_id) {
                bw.toggle_window_fullscreen();
            }
        }
        BrowserShortcut::EscapeOverlay => {
            if let Some(bw) = windows.get_mut(&window_id) {
                bw.close_all_overlays();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn open_internal_tab(
    display_url: &str,
    window_id: WindowId,
    windows: &mut HashMap<WindowId, BrowserWindow>,
    next_tab_id: &mut u64,
    dl_dir_shared: &Arc<Mutex<PathBuf>>,
    adblock: &Arc<AdblockState>,
    tools: &yt::ToolPaths,
    proxy: &EventLoopProxy<BrowserEvent>,
    db: &BrowserDb,
) {
    if let Some(bw) = windows.get_mut(&window_id) {
        let real = browser::internal_to_real_url(display_url)
            .unwrap_or_else(|| browser::NEWTAB_URL.to_string());
        create_tab_in_window(
            bw,
            window_id,
            next_tab_id,
            real,
            false,
            None,
            true,
            dl_dir_shared,
            adblock,
            proxy,
        );
        bw.push_state(db, adblock, tools);
    }
}

fn adjust_zoom(
    windows: &mut HashMap<WindowId, BrowserWindow>,
    window_id: WindowId,
    delta: f64,
    db: &BrowserDb,
    adblock: &AdblockState,
    tools: &yt::ToolPaths,
) {
    if let Some(bw) = windows.get_mut(&window_id) {
        if let Some(t) = bw.active_tab_mut() {
            t.zoom = (t.zoom + delta).clamp(0.5, 3.0);
            browser::tab_set_zoom(t.id, t.zoom);
            if !browser::is_internal_origin(&t.url) {
                let h = browser::extract_host(&t.url);
                let _ = db.set_domain_zoom(&h, t.zoom);
            }
        }
        bw.push_state(db, adblock, tools);
    }
}

fn set_zoom(
    windows: &mut HashMap<WindowId, BrowserWindow>,
    window_id: WindowId,
    value: f64,
    db: &BrowserDb,
    adblock: &AdblockState,
    tools: &yt::ToolPaths,
) {
    if let Some(bw) = windows.get_mut(&window_id) {
        if let Some(t) = bw.active_tab_mut() {
            t.zoom = value.clamp(0.5, 3.0);
            browser::tab_set_zoom(t.id, t.zoom);
            if !browser::is_internal_origin(&t.url) {
                let h = browser::extract_host(&t.url);
                let _ = db.set_domain_zoom(&h, t.zoom);
            }
        }
        bw.push_state(db, adblock, tools);
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_chrome_msg(
    msg: ChromeMsg,
    window_id: WindowId,
    target: &EventLoopWindowTarget<BrowserEvent>,
    windows: &mut HashMap<WindowId, BrowserWindow>,
    db: &BrowserDb,
    settings: &mut BrowserSettings,
    app_data_dir: &Path,
    dl_dir_shared: &Arc<Mutex<PathBuf>>,
    adblock: &Arc<AdblockState>,
    tools: &yt::ToolPaths,
    tool_installing: &Arc<AtomicBool>,
    downloads: &mut Vec<DownloadRecord>,
    next_tab_id: &mut u64,
    yt_dl_seq: &mut u64,
    runtime: &Arc<tokio::runtime::Runtime>,
    http_client: &reqwest::Client,
    proxy: &EventLoopProxy<BrowserEvent>,
    control_flow: &mut ControlFlow,
) {
    match msg {
        ChromeMsg::NewTab => handle_shortcut(
            BrowserShortcut::NewTab,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::NewTabNext { tab_id } => {
            if let Some(bw) = windows.get_mut(&window_id) {
                let idx = bw.tabs.iter().position(|t| t.id == tab_id).map(|i| i + 1);
                create_tab_in_window(
                    bw,
                    window_id,
                    next_tab_id,
                    browser::NEWTAB_URL.to_string(),
                    false,
                    idx,
                    true,
                    dl_dir_shared,
                    adblock,
                    proxy,
                );
                bw.push_state(db, adblock, tools);
            }
        }
        ChromeMsg::DuplicateTab { tab_id } => {
            if let Some(bw) = windows.get_mut(&window_id) {
                let info = bw
                    .tabs
                    .iter()
                    .enumerate()
                    .find(|(_, t)| t.id == tab_id)
                    .map(|(i, t)| (i + 1, t.url.clone()));
                if let Some((idx, url)) = info {
                    create_tab_in_window(
                        bw,
                        window_id,
                        next_tab_id,
                        url,
                        false,
                        Some(idx),
                        true,
                        dl_dir_shared,
                        adblock,
                        proxy,
                    );
                    bw.push_state(db, adblock, tools);
                }
            }
        }
        ChromeMsg::TogglePinTab { tab_id } => {
            if let Some(bw) = windows.get_mut(&window_id) {
                if let Some(pos) = bw.tabs.iter().position(|t| t.id == tab_id) {
                    let new_pin = !bw.tabs[pos].pinned;
                    bw.tabs[pos].pinned = new_pin;
                    let pinned_cnt = bw.tabs.iter().filter(|t| t.pinned).count();
                    let dest = if new_pin {
                        pinned_cnt.saturating_sub(1)
                    } else {
                        pinned_cnt
                    };
                    let tab = bw.tabs.remove(pos);
                    bw.tabs.insert(dest.min(bw.tabs.len()), tab);
                    bw.push_state(db, adblock, tools);
                }
            }
        }
        ChromeMsg::ToggleMuteTab { tab_id } => {
            if let Some(bw) = windows.get_mut(&window_id) {
                if let Some(t) = bw.tab_by_id_mut(tab_id) {
                    t.muted = !t.muted;
                    browser::tab_set_muted(t.id, t.muted);
                }
                bw.push_state(db, adblock, tools);
            }
        }
        ChromeMsg::ReloadTab { tab_id } => browser::tab_reload(tab_id),
        ChromeMsg::CloseOtherTabs { tab_id } => {
            if let Some(bw) = windows.get_mut(&window_id) {
                let snapshot: Vec<(u64, bool)> = bw.tabs.iter().map(|t| (t.id, t.pinned)).collect();
                for id in browser::tab_ids_to_close_others(&snapshot, tab_id) {
                    let _ = close_tab_in_window(bw, id, db, adblock, tools);
                }
                bw.push_state(db, adblock, tools);
            }
        }
        ChromeMsg::CloseTabsRight { tab_id } => {
            if let Some(bw) = windows.get_mut(&window_id) {
                let snapshot: Vec<(u64, bool)> = bw.tabs.iter().map(|t| (t.id, t.pinned)).collect();
                for id in browser::tab_ids_to_close_right(&snapshot, tab_id) {
                    let _ = close_tab_in_window(bw, id, db, adblock, tools);
                }
                bw.push_state(db, adblock, tools);
            }
        }
        ChromeMsg::ActivateTab { tab_id } => {
            if let Some(bw) = windows.get_mut(&window_id) {
                bw.force_close_popovers();
                bw.activate_tab(tab_id);
                bw.push_state(db, adblock, tools);
            }
        }
        ChromeMsg::CloseTab { tab_id } => {
            let close_win = windows
                .get_mut(&window_id)
                .map(|bw| close_tab_in_window(bw, tab_id, db, adblock, tools))
                .unwrap_or(false);
            if close_win {
                if let Some(bw) = windows.remove(&window_id) {
                    drop(bw.chrome);
                    drop(bw.window);
                }
                if windows.is_empty() {
                    *control_flow = ControlFlow::Exit;
                }
            }
        }
        ChromeMsg::CloseActiveTab => handle_shortcut(
            BrowserShortcut::CloseTab,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::ReopenTab => handle_shortcut(
            BrowserShortcut::ReopenClosedTab,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::MoveTab { tab_id, to_index } => {
            let mut moved_regular = false;
            if let Some(bw) = windows.get_mut(&window_id) {
                if browser::move_tab(&mut bw.tabs, |t| t.id, |t| t.pinned, tab_id, to_index) {
                    bw.push_state(db, adblock, tools);
                    moved_regular = !bw.incognito;
                }
            }
            if moved_regular {
                save_main_session(windows, db);
            }
        }
        ChromeMsg::NextTab => handle_shortcut(
            BrowserShortcut::NextTab,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::PrevTab => handle_shortcut(
            BrowserShortcut::PrevTab,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::Back => handle_shortcut(
            BrowserShortcut::GoBack,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::Forward => handle_shortcut(
            BrowserShortcut::GoForward,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::Reload => handle_shortcut(
            BrowserShortcut::Reload,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::HardReload => handle_shortcut(
            BrowserShortcut::HardReload,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::Stop => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_stop(bw.active_tab_id);
                }
            }
        }
        ChromeMsg::Navigate { input } => {
            let resolved = browser::resolve_omnibox_input(&input, &settings.search_engine);
            if let Some(bw) = windows.get_mut(&window_id) {
                bw.force_close_popovers();
                if bw.active_tab_id != 0 {
                    browser::tab_navigate(bw.active_tab_id, &resolved);
                    browser::focus_controller(bw.active_tab_id);
                }
            }
        }
        ChromeMsg::OpenUrlTab { url } => {
            let resolved = browser::resolve_omnibox_input(&url, &settings.search_engine);
            if let Some(bw) = windows.get_mut(&window_id) {
                create_tab_in_window(
                    bw,
                    window_id,
                    next_tab_id,
                    resolved,
                    false,
                    None,
                    true,
                    dl_dir_shared,
                    adblock,
                    proxy,
                );
                bw.push_state(db, adblock, tools);
            }
        }
        ChromeMsg::OmniboxSuggest { query } => {
            let items = db
                .suggest_omnibox(&query, &settings.search_engine, 7)
                .unwrap_or_default();
            if let Some(bw) = windows.get(&window_id) {
                send_to_chrome(&bw.chrome, &json!({ "type": "suggestions", "items": items }));
            }
        }
        ChromeMsg::ToggleBookmark => handle_shortcut(
            BrowserShortcut::ToggleBookmark,
            window_id,
            target,
            windows,
            db,
            settings,
            dl_dir_shared,
            adblock,
            tools,
            downloads,
            next_tab_id,
            proxy,
            control_flow,
        ),
        ChromeMsg::SiteToggleWhitelist { host } => {
            let next_allowed = !adblock.is_whitelisted(&host);
            adblock.set_whitelisted(&host, next_allowed);
            let _ = db.set_adblock_whitelisted(&host, next_allowed);
            push_state_all(windows, db, adblock, tools);
        }
        ChromeMsg::SiteClearData { host } => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::clear_domain_cookies(bw.active_tab_id, &host, window_id, proxy.clone());
                }
            }
        }
        ChromeMsg::Overlay { popover, find } => {
            if let Some(bw) = windows.get_mut(&window_id) {
                bw.popover_open = popover;
                bw.find_open = find;
                bw.sync_overlay_flag();
                bw.apply_layout();
            }
        }
        ChromeMsg::MenuAction { action } => match action.as_str() {
            "new_tab" => handle_shortcut(
                BrowserShortcut::NewTab,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "new_window" => handle_shortcut(
                BrowserShortcut::NewWindow,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "new_incognito" => handle_shortcut(
                BrowserShortcut::NewIncognitoWindow,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "toggle_bookmarks_bar" => handle_shortcut(
                BrowserShortcut::ToggleBookmarksBar,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "open_bookmarks" => handle_shortcut(
                BrowserShortcut::OpenBookmarks,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "open_history" => handle_shortcut(
                BrowserShortcut::OpenHistory,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "open_downloads" => handle_shortcut(
                BrowserShortcut::OpenDownloads,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "open_find" => handle_shortcut(
                BrowserShortcut::FindInPage,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "open_devtools" => handle_shortcut(
                BrowserShortcut::OpenDevTools,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "view_source" => handle_shortcut(
                BrowserShortcut::ViewSource,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "print_page" => handle_shortcut(
                BrowserShortcut::PrintPage,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "save_page" => handle_shortcut(
                BrowserShortcut::SavePage,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "zoom_in" => adjust_zoom(windows, window_id, 0.1, db, adblock, tools),
            "zoom_out" => adjust_zoom(windows, window_id, -0.1, db, adblock, tools),
            "toggle_fullscreen" => handle_shortcut(
                BrowserShortcut::ToggleFullscreen,
                window_id,
                target,
                windows,
                db,
                settings,
                dl_dir_shared,
                adblock,
                tools,
                downloads,
                next_tab_id,
                proxy,
                control_flow,
            ),
            "open_settings" => open_internal_tab(
                browser::SETTINGS_DISPLAY,
                window_id,
                windows,
                next_tab_id,
                dl_dir_shared,
                adblock,
                tools,
                proxy,
                db,
            ),
            _ => {}
        },
        ChromeMsg::ZoomReset => set_zoom(windows, window_id, 1.0, db, adblock, tools),
        ChromeMsg::FindStart { term } => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_start_find(bw.active_tab_id, &term);
                }
            }
        }
        ChromeMsg::FindNext { term } => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_find_next(bw.active_tab_id, &term);
                }
            }
        }
        ChromeMsg::FindPrev { term } => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_find_prev(bw.active_tab_id, &term);
                }
            }
        }
        ChromeMsg::FindStop => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::tab_stop_find(bw.active_tab_id);
                }
            }
        }
        ChromeMsg::YtDownloadVideo { stream_id } => {
            let picked = windows
                .get(&window_id)
                .and_then(|bw| bw.active_tab())
                .and_then(|t| t.yt_info.as_ref())
                .and_then(|info| {
                    info.video_streams
                        .iter()
                        .find(|s| s.id == stream_id)
                        .cloned()
                        .map(|stream| RetryJob::YtVideo {
                            video_id: info.video_id.clone(),
                            title: info.title.clone(),
                            stream,
                        })
                });
            if let Some(job) = picked {
                let owner = windows
                    .get(&window_id)
                    .map(|bw| bw.window.hwnd())
                    .unwrap_or(0);
                if let Some(out_dir) = prompt_and_remember_download_dir(
                    owner,
                    db,
                    settings,
                    dl_dir_shared,
                    windows,
                    adblock,
                    tools,
                ) {
                    spawn_retry_job(
                        job,
                        tools,
                        out_dir,
                        db,
                        downloads,
                        windows,
                        yt_dl_seq,
                        runtime,
                        http_client,
                        proxy,
                    );
                }
            }
        }
        ChromeMsg::YtDownloadAudio { stream_id } => {
            let picked = windows
                .get(&window_id)
                .and_then(|bw| bw.active_tab())
                .and_then(|t| t.yt_info.as_ref())
                .and_then(|info| {
                    info.audio_streams
                        .iter()
                        .find(|s| s.id == stream_id)
                        .cloned()
                        .map(|stream| RetryJob::YtAudio {
                            video_id: info.video_id.clone(),
                            title: info.title.clone(),
                            stream,
                        })
                });
            if let Some(job) = picked {
                let owner = windows
                    .get(&window_id)
                    .map(|bw| bw.window.hwnd())
                    .unwrap_or(0);
                if let Some(out_dir) = prompt_and_remember_download_dir(
                    owner,
                    db,
                    settings,
                    dl_dir_shared,
                    windows,
                    adblock,
                    tools,
                ) {
                    spawn_retry_job(
                        job,
                        tools,
                        out_dir,
                        db,
                        downloads,
                        windows,
                        yt_dl_seq,
                        runtime,
                        http_client,
                        proxy,
                    );
                }
            }
        }
        ChromeMsg::YtDownloadThumbnail { as_png } => {
            let picked = windows
                .get(&window_id)
                .and_then(|bw| bw.active_tab())
                .and_then(|t| t.yt_info.as_ref())
                .and_then(|info| {
                    info.thumbnail.as_ref().map(|th| RetryJob::YtThumb {
                        video_id: info.video_id.clone(),
                        title: info.title.clone(),
                        thumb_url: th.url.clone(),
                        as_png,
                    })
                });
            if let Some(job) = picked {
                let owner = windows
                    .get(&window_id)
                    .map(|bw| bw.window.hwnd())
                    .unwrap_or(0);
                if let Some(out_dir) = prompt_and_remember_download_dir(
                    owner,
                    db,
                    settings,
                    dl_dir_shared,
                    windows,
                    adblock,
                    tools,
                ) {
                    spawn_retry_job(
                        job,
                        tools,
                        out_dir,
                        db,
                        downloads,
                        windows,
                        yt_dl_seq,
                        runtime,
                        http_client,
                        proxy,
                    );
                }
            }
        }
        ChromeMsg::InstallYtTools => {
            spawn_install_tools(
                settings,
                app_data_dir,
                tool_installing,
                runtime,
                http_client,
                proxy,
            );
        }
        ChromeMsg::PauseDownload { id } => {
            if let Some(rec) = downloads.iter().find(|d| d.id == id) {
                if let Some(slot) = rec.dl_slot {
                    browser::pause_web_download(slot);
                }
            }
        }
        ChromeMsg::ResumeDownload { id } => {
            if let Some(rec) = downloads.iter().find(|d| d.id == id) {
                if let Some(slot) = rec.dl_slot {
                    browser::resume_web_download(slot);
                }
            }
        }
        ChromeMsg::CancelDownload { id } => {
            if let Some(rec) = downloads.iter_mut().find(|d| d.id == id) {
                if let Some(slot) = rec.dl_slot {
                    browser::cancel_web_download(slot);
                }
                if let Some(tok) = rec.yt_cancel.take() {
                    tok.cancel();
                }
            }
        }
        ChromeMsg::RetryDownload { id } => {
            let retry_opt = downloads
                .iter()
                .find(|d| d.id == id)
                .and_then(|d| d.retry.clone());
            if let Some(job) = retry_opt {
                let owner = windows
                    .get(&window_id)
                    .map(|bw| bw.window.hwnd())
                    .unwrap_or(0);
                if let Some(out_dir) = prompt_and_remember_download_dir(
                    owner,
                    db,
                    settings,
                    dl_dir_shared,
                    windows,
                    adblock,
                    tools,
                ) {
                    spawn_retry_job(
                        job,
                        tools,
                        out_dir,
                        db,
                        downloads,
                        windows,
                        yt_dl_seq,
                        runtime,
                        http_client,
                        proxy,
                    );
                }
            }
        }
        ChromeMsg::OpenFile { path } => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            open_path_shell(owner, window_id, &path, proxy);
        }
        ChromeMsg::RevealFile { path } => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            reveal_path_shell(owner, &path);
        }
        ChromeMsg::OpenDownloadDir => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            let dir = dl_dir_shared
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| yt::download_dir());
            open_dir_shell(owner, &dir);
        }
        ChromeMsg::PickDownloadDir => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            let _ = prompt_and_remember_download_dir(
                owner,
                db,
                settings,
                dl_dir_shared,
                windows,
                adblock,
                tools,
            );
        }
        ChromeMsg::FocusContent => {
            if let Some(bw) = windows.get(&window_id) {
                if bw.active_tab_id != 0 {
                    browser::focus_controller(bw.active_tab_id);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_internal_msg(
    msg: InternalMsg,
    window_id: WindowId,
    tab_id: u64,
    windows: &mut HashMap<WindowId, BrowserWindow>,
    db: &BrowserDb,
    settings: &mut BrowserSettings,
    app_data_dir: &Path,
    dl_dir_shared: &Arc<Mutex<PathBuf>>,
    adblock: &Arc<AdblockState>,
    tools: &yt::ToolPaths,
    tool_installing: &Arc<AtomicBool>,
    runtime: &Arc<tokio::runtime::Runtime>,
    http_client: &reqwest::Client,
    proxy: &EventLoopProxy<BrowserEvent>,
) {
    match msg {
        InternalMsg::Navigate { input } => {
            let resolved = browser::resolve_omnibox_input(&input, &settings.search_engine);
            browser::tab_navigate(tab_id, &resolved);
        }
        InternalMsg::NewtabGet => {
            let bookmarks = db.list_bookmarks().unwrap_or_default();
            let top_sites = db.top_sites(8).unwrap_or_default();
            send_to_internal(
                tab_id,
                &json!({ "type": "newtab_data", "bookmarks": bookmarks, "top_sites": top_sites }),
            );
        }
        InternalMsg::HistoryList { query } => {
            let items = db.search_history(&query, 200).unwrap_or_default();
            send_to_internal(tab_id, &json!({ "type": "history_data", "items": items }));
        }
        InternalMsg::HistoryDelete { id } => {
            let _ = db.delete_history(id);
            let items = db.search_history("", 200).unwrap_or_default();
            send_to_internal(tab_id, &json!({ "type": "history_data", "items": items }));
        }
        InternalMsg::HistoryClear => {
            let _ = db.clear_history();
            send_to_internal(tab_id, &json!({ "type": "history_data", "items": [] }));
        }
        InternalMsg::BookmarksList => {
            let items = db.list_bookmarks().unwrap_or_default();
            send_to_internal(tab_id, &json!({ "type": "bookmarks_data", "items": items }));
        }
        InternalMsg::BookmarkAdd { title, url, folder } => {
            let resolved = browser::resolve_omnibox_input(&url, &settings.search_engine);
            let f = if folder.trim().is_empty() {
                "Bookmarks"
            } else {
                folder.trim()
            };
            let _ = db.add_bookmark(&resolved, &title, f);
            let items = db.list_bookmarks().unwrap_or_default();
            send_to_internal(tab_id, &json!({ "type": "bookmarks_data", "items": items }));
            push_state_all(windows, db, adblock, tools);
        }
        InternalMsg::BookmarkEdit {
            id,
            title,
            url,
            folder,
        } => {
            let _ = db.edit_bookmark(id, &title, &url, &folder);
            let items = db.list_bookmarks().unwrap_or_default();
            send_to_internal(tab_id, &json!({ "type": "bookmarks_data", "items": items }));
            push_state_all(windows, db, adblock, tools);
        }
        InternalMsg::BookmarkDelete { id } => {
            let _ = db.delete_bookmark(id);
            let items = db.list_bookmarks().unwrap_or_default();
            send_to_internal(tab_id, &json!({ "type": "bookmarks_data", "items": items }));
            push_state_all(windows, db, adblock, tools);
        }
        InternalMsg::ImportBookmarksHtml => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            if let Some(path) = browser::pick_html_file_dialog(owner) {
                let status = match std::fs::read_to_string(&path) {
                    Ok(html) => match db.import_bookmarks_html(&html) {
                        Ok(n) => format!("Đã nhập {n} dấu trang."),
                        Err(e) => format!("Lỗi lưu dấu trang: {e}"),
                    },
                    Err(e) => format!("Không đọc được tệp HTML: {e}"),
                };
                let items = db.list_bookmarks().unwrap_or_default();
                send_to_internal(tab_id, &json!({ "type": "bookmarks_data", "items": items }));
                send_to_internal(tab_id, &json!({ "type": "status", "text": status }));
                push_state_all(windows, db, adblock, tools);
            }
        }
        InternalMsg::DownloadsList { kind } => {
            let items = db.list_downloads_filtered(&kind, 200).unwrap_or_default();
            send_to_internal(tab_id, &json!({ "type": "downloads_data", "items": items }));
        }
        InternalMsg::DownloadDelete { id } => {
            let _ = db.delete_download(id);
            let items = db.list_downloads_filtered("all", 200).unwrap_or_default();
            send_to_internal(tab_id, &json!({ "type": "downloads_data", "items": items }));
        }
        InternalMsg::DownloadsClear => {
            let _ = db.clear_downloads();
            send_to_internal(tab_id, &json!({ "type": "downloads_data", "items": [] }));
        }
        InternalMsg::SettingsGet => push_settings_payload(tab_id, db, settings, app_data_dir),
        InternalMsg::SettingsSave { settings: updated } => {
            if db.save_settings(&updated).is_ok() {
                *settings = updated;
                adblock
                    .enabled
                    .store(settings.adblock_enabled, Ordering::Relaxed);
                if let Ok(mut g) = dl_dir_shared.lock() {
                    *g = BrowserDb::resolved_download_dir(settings);
                }
                for bw in windows.values_mut() {
                    bw.bookmarks_bar_visible = settings.bookmarks_bar_visible;
                    bw.apply_layout();
                }
                let refreshed = current_tools(settings, app_data_dir);
                push_state_all(windows, db, adblock, &refreshed);
                push_settings_payload(tab_id, db, settings, app_data_dir);
                send_to_internal(
                    tab_id,
                    &json!({ "type": "status", "text": "Đã lưu cài đặt." }),
                );
            }
        }
        InternalMsg::PickDownloadDir => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            if prompt_and_remember_download_dir(
                owner,
                db,
                settings,
                dl_dir_shared,
                windows,
                adblock,
                tools,
            )
            .is_some()
            {
                push_settings_payload(tab_id, db, settings, app_data_dir);
                send_to_internal(
                    tab_id,
                    &json!({ "type": "status", "text": "Đã cập nhật thư mục tải về." }),
                );
            }
        }
        InternalMsg::PickToolsDir => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            if let Some(dir) = browser::pick_folder_dialog(owner, "Chọn thư mục yt-dlp / ffmpeg") {
                settings.tools_dir = dir;
                let _ = db.save_settings(settings);
                let refreshed = current_tools(settings, app_data_dir);
                push_state_all(windows, db, adblock, &refreshed);
                push_settings_payload(tab_id, db, settings, app_data_dir);
                send_to_internal(
                    tab_id,
                    &json!({ "type": "status", "text": "Đã cập nhật thư mục công cụ." }),
                );
            }
        }
        InternalMsg::InstallYtTools => {
            spawn_install_tools(
                settings,
                app_data_dir,
                tool_installing,
                runtime,
                http_client,
                proxy,
            );
        }
        InternalMsg::WhitelistRemove { host } => {
            adblock.set_whitelisted(&host, false);
            let _ = db.set_adblock_whitelisted(&host, false);
            push_state_all(windows, db, adblock, tools);
            push_settings_payload(tab_id, db, settings, app_data_dir);
        }
        InternalMsg::ClearBrowsingDataRange {
            range,
            history,
            cookies,
            cache,
            downloads,
        } => {
            let now = now_unix();
            let since_opt = match range.as_str() {
                "1h" => Some((now - 3600).max(0)),
                "24h" => Some((now - 86_400).max(0)),
                "7d" => Some((now - 7 * 86_400).max(0)),
                _ => None,
            };
            if history {
                let _ = db.clear_history_since(since_opt.unwrap_or(0));
            }
            if downloads {
                let _ = db.clear_downloads_since(since_opt.unwrap_or(0));
            }
            if cookies || cache {
                browser::clear_browsing_data_selective(
                    tab_id,
                    cookies,
                    cache,
                    since_opt.map(|s| s as f64),
                    window_id,
                    proxy.clone(),
                );
            } else {
                send_to_internal(
                    tab_id,
                    &json!({ "type": "status", "text": "Đã xóa dữ liệu đã chọn." }),
                );
            }
        }
        InternalMsg::OpenFile { path } => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            open_path_shell(owner, window_id, &path, proxy);
        }
        InternalMsg::RevealFile { path } => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            reveal_path_shell(owner, &path);
        }
        InternalMsg::OpenDownloadDir => {
            let owner = windows
                .get(&window_id)
                .map(|bw| bw.window.hwnd())
                .unwrap_or(0);
            let dir = dl_dir_shared
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| yt::download_dir());
            open_dir_shell(owner, &dir);
        }
    }
}
