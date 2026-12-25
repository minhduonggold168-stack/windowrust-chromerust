use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
    ICoreWebView2Controller2, ICoreWebView2Deferral, ICoreWebView2DownloadOperation,
    ICoreWebView2Environment, ICoreWebView2Environment10, ICoreWebView2Environment15,
    ICoreWebView2Environment9, ICoreWebView2EnvironmentOptions, ICoreWebView2Find,
    ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Profile2, ICoreWebView2Settings4,
    ICoreWebView2_11, ICoreWebView2_13, ICoreWebView2_15, ICoreWebView2_16, ICoreWebView2_2,
    ICoreWebView2_25, ICoreWebView2_28, ICoreWebView2_3, ICoreWebView2_4, ICoreWebView2_8,
    COREWEBVIEW2_BROWSING_DATA_KINDS, COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE,
    COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES, COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
    COREWEBVIEW2_COLOR, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
    COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR, COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND,
    COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE, COREWEBVIEW2_DOWNLOAD_STATE,
    COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
    COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED, COREWEBVIEW2_KEY_EVENT_KIND,
    COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK, COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
};
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, BytesReceivedChangedEventHandler,
    ClearBrowsingDataCompletedHandler, ContainsFullScreenElementChangedEventHandler,
    ContextMenuRequestedEventHandler, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    CustomItemSelectedEventHandler, DocumentTitleChangedEventHandler, DownloadStartingEventHandler,
    FaviconChangedEventHandler, FindActiveMatchIndexChangedEventHandler,
    FindMatchCountChangedEventHandler, FindStartCompletedHandler, GetCookiesCompletedHandler,
    HistoryChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler,
    IsMutedChangedEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler,
    ShowSaveAsUICompletedHandler, SourceChangedEventHandler, StateChangedEventHandler,
    TrySuspendCompletedHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler,
};
use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IStream, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, SHCreateMemStream, FOS_FILEMUSTEXIST, FOS_PICKFOLDERS,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassExW, SetWindowPos, CS_HREDRAW, CS_VREDRAW,
    HCURSOR, HICON, SWP_NOACTIVATE, SWP_NOZORDER, WINDOW_EX_STYLE, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_VISIBLE,
};

use crate::db::{now_unix, BrowserSettings, SessionTab};
use crate::yt;

pub const INTERNAL_ORIGIN: &str = "https://chromerust.internal";
pub const NEWTAB_URL: &str = "https://chromerust.internal/newtab";
pub const NEWTAB_DISPLAY: &str = "chromerust://newtab";
pub const HISTORY_DISPLAY: &str = "chromerust://history";
pub const BOOKMARKS_DISPLAY: &str = "chromerust://bookmarks";
pub const DOWNLOADS_DISPLAY: &str = "chromerust://downloads";
pub const SETTINGS_DISPLAY: &str = "chromerust://settings";
pub const PLAYER_DISPLAY: &str = "chromerust://player";

static PLAYER_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static PLAYER_TOKENS: std::sync::OnceLock<Mutex<HashMap<String, std::path::PathBuf>>> =
    std::sync::OnceLock::new();

pub fn register_local_media(path: &Path) -> String {
    let map = PLAYER_TOKENS.get_or_init(|| Mutex::new(HashMap::new()));
    let id = PLAYER_SEQ.fetch_add(1, Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let token = format!("{id:x}-{stamp:x}");
    if let Ok(mut g) = map.lock() {
        if g.len() >= 32 {
            g.clear();
        }
        g.insert(token.clone(), path.to_path_buf());
    }
    token
}

fn lookup_local_media(token: &str) -> Option<std::path::PathBuf> {
    PLAYER_TOKENS
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.get(token).cloned())
}

fn extract_query_param<'a>(uri: &'a str, key: &str) -> Option<&'a str> {
    let query = uri.split_once('?')?.1.split('#').next().unwrap_or("");
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key && !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

fn media_mime_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp4") | Some("m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("mov") => "video/quicktime",
        Some("avi") => "video/x-msvideo",
        Some("m4a") => "audio/mp4",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        _ => "application/octet-stream",
    }
}

fn parse_http_range(header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let (start_s, end_s) = spec.split_once('-')?;
    if start_s.is_empty() {
        let suffix: u64 = end_s.trim().parse().ok()?;
        let len = suffix.min(total);
        return Some((total - len, total - 1));
    }
    let start: u64 = start_s.trim().parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.trim().is_empty() {
        (start.saturating_add(4 * 1024 * 1024 - 1)).min(total - 1)
    } else {
        end_s.trim().parse::<u64>().ok()?.min(total - 1)
    };
    (end >= start).then_some((start, end))
}

fn html_escape_basic(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn build_player_html(token: &str, file_path: &Path) -> String {
    let name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_path.to_string_lossy().into_owned());
    let esc_name = html_escape_basic(&name);
    let esc_path = serde_json::to_string(&file_path.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "\"\"".to_string());
    let esc_tok = html_escape_basic(token);
    let is_audio = matches!(
        file_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("mp3") | Some("m4a") | Some("wav") | Some("ogg")
    );
    let media_tag = if is_audio {
        format!(r#"<audio controls autoplay src="/media?token={esc_tok}" style="width:min(720px,92vw)"></audio>"#)
    } else {
        format!(r#"<video controls autoplay playsinline src="/media?token={esc_tok}" style="max-width:96vw;max-height:calc(100vh - 88px);background:#000;border-radius:6px"></video>"#)
    };
    format!(
        r#"<!doctype html><html lang="vi"><head><meta charset="utf-8"><title>{esc_name}</title>
<style>
*{{box-sizing:border-box}}html,body{{margin:0;height:100%;background:#161617;color:#ECECED;font-family:'Segoe UI Variable','Segoe UI',sans-serif}}
.bar{{height:48px;padding:0 16px;display:flex;align-items:center;justify-content:space-between;gap:12px;border-bottom:1px solid #2C2C30;background:#161617}}
.name{{font-size:13px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}}
.btn{{height:28px;padding:0 12px;border:1px solid #2C2C30;border-radius:5px;background:#202022;color:#ECECED;font-size:12px;cursor:pointer}}
.btn:hover{{background:#28282B}}
.stage{{height:calc(100vh - 48px);display:flex;align-items:center;justify-content:center;padding:12px}}
</style></head><body>
<div class="bar"><div class="name" title="{esc_name}">{esc_name}</div><button class="btn" id="rev">Mở thư mục</button></div>
<div class="stage">{media_tag}</div>
<script>document.getElementById('rev').addEventListener('click',()=>window.chrome.webview.postMessage(JSON.stringify({{type:'reveal_file',path:{esc_path}}})));</script>
</body></html>"#
    )
}

const PAGES_HTML: &str = include_str!("../ui/pages.html");
const DOWNLOAD_THROTTLE: Duration = Duration::from_millis(120);
const MAX_CLOSED_TABS: usize = 25;

const AD_TRACKER_HOSTS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "google-analytics.com",
    "googletagmanager.com",
    "taboola.com",
    "outbrain.com",
    "amazon-adsystem.com",
    "adnxs.com",
    "criteo.com",
    "scorecardresearch.com",
    "analytics.tiktok.com",
    "ads.yahoo.com",
    "hotjar.com",
    "ads-twitter.com",
    "advertising.com",
    "moatads.com",
    "quantserve.com",
];

pub struct AdblockState {
    pub enabled: AtomicBool,
    pub whitelist: Mutex<HashSet<String>>,
}

impl AdblockState {
    pub fn new(enabled: bool, hosts: Vec<String>) -> Self {
        let set = hosts
            .into_iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        Self {
            enabled: AtomicBool::new(enabled),
            whitelist: Mutex::new(set),
        }
    }

    pub fn is_whitelisted(&self, host: &str) -> bool {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() {
            return false;
        }
        self.whitelist
            .lock()
            .map(|g| g.contains(&h))
            .unwrap_or(false)
    }

    pub fn set_whitelisted(&self, host: &str, allowed: bool) {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() {
            return;
        }
        if let Ok(mut g) = self.whitelist.lock() {
            if allowed {
                g.insert(h);
            } else {
                g.remove(&h);
            }
        }
    }
}

pub fn is_ad_or_tracker_url(uri: &str) -> bool {
    let (host, path_q) = extract_host_and_path(uri);
    if host.is_empty() || is_auth_domain(uri) {
        return false;
    }
    if AD_TRACKER_HOSTS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
    {
        return true;
    }
    if (host == "connect.facebook.net" || host == "www.facebook.com") && path_q.starts_with("/tr") {
        return true;
    }
    false
}

pub fn extract_host(uri: &str) -> String {
    let (h, _) = extract_host_and_path(uri);
    h
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserShortcut {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    NextTab,
    PrevTab,
    SelectTab(usize),
    FocusOmnibox,
    Reload,
    HardReload,
    ToggleBookmark,
    ToggleBookmarksBar,
    OpenHistory,
    OpenDownloads,
    OpenBookmarks,
    OpenDevTools,
    ViewSource,
    PrintPage,
    SavePage,
    FindInPage,
    NewWindow,
    NewIncognitoWindow,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    GoBack,
    GoForward,
    ToggleFullscreen,
    EscapeOverlay,
}

#[derive(Debug)]
pub enum BrowserEvent {
    ChromeIpc {
        window_id: WindowId,
        raw: String,
    },
    InternalPageIpc {
        window_id: WindowId,
        tab_id: u64,
        raw: String,
    },
    TabReady {
        window_id: WindowId,
        tab_id: u64,
        ok: bool,
    },
    PopupReady {
        popup_window_id: WindowId,
        deferral_slot: u64,
        ok: bool,
    },
    TabNavStarting {
        window_id: WindowId,
        tab_id: u64,
        url: String,
    },
    TabSourceChanged {
        window_id: WindowId,
        tab_id: u64,
        url: String,
    },
    TabNavCompleted {
        window_id: WindowId,
        tab_id: u64,
        url: String,
        success: bool,
    },
    TabHistoryChanged {
        window_id: WindowId,
        tab_id: u64,
        can_back: bool,
        can_forward: bool,
    },
    TabTitleChanged {
        window_id: WindowId,
        tab_id: u64,
        title: String,
    },
    TabFaviconChanged {
        window_id: WindowId,
        tab_id: u64,
        favicon_url: String,
    },
    TabAudioChanged {
        window_id: WindowId,
        tab_id: u64,
        playing: bool,
    },
    TabMutedChanged {
        window_id: WindowId,
        tab_id: u64,
        muted: bool,
    },
    TabFullscreenChanged {
        window_id: WindowId,
        tab_id: u64,
        fullscreen: bool,
    },
    TabCloseRequested {
        window_id: WindowId,
        tab_id: u64,
    },
    ContextMenuAction {
        window_id: WindowId,
        #[allow(dead_code)]
        tab_id: u64,
        action: String,
        payload: String,
    },
    OpenNewTab {
        window_id: WindowId,
        url: String,
        activate: bool,
    },
    OAuthPopupRequested {
        #[allow(dead_code)]
        parent_window_id: WindowId,
        deferral_slot: u64,
        url: String,
        width: Option<u32>,
        height: Option<u32>,
        left: Option<i32>,
        top: Option<i32>,
        in_private: bool,
    },
    PopupTitleChanged {
        popup_window_id: WindowId,
        title: String,
    },
    ClosePopupWindow(WindowId),
    WebDownloadStarted {
        window_id: WindowId,
        dl_slot: u64,
        url: String,
        filename: String,
        path: String,
        total_bytes: Option<u64>,
    },
    WebDownloadProgress {
        dl_slot: u64,
        state: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        path: String,
    },
    FindUpdated {
        window_id: WindowId,
        tab_id: u64,
        active_index: i32,
        match_count: i32,
    },
    Shortcut {
        window_id: WindowId,
        shortcut: BrowserShortcut,
    },
    TabSuspendResult {
        window_id: WindowId,
        tab_id: u64,
        suspended: bool,
    },
    BrowsingDataCleared {
        window_id: WindowId,
        kind: String,
    },
    DomainCookiesCleared {
        window_id: WindowId,
        domain: String,
        count: usize,
    },
    YtProbeDone {
        tab_id: u64,
        seq: u64,
        info: yt::VideoInfo,
    },
    YtDownloadUpdate {
        dl_id: i64,
        seq: u64,
        progress: yt::DownloadProgress,
    },
    ToolInstallUpdate {
        progress: yt::ToolInstallProgress,
    },
    SleepTick,
}

#[derive(Clone, Debug)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
}

#[derive(Default)]
pub struct ClosedTabStack {
    items: Vec<ClosedTab>,
}

impl ClosedTabStack {
    pub fn push(&mut self, url: String, title: String) {
        if url.trim().is_empty() {
            return;
        }
        if self.items.len() >= MAX_CLOSED_TABS {
            self.items.remove(0);
        }
        self.items.push(ClosedTab { url, title });
    }

    pub fn pop(&mut self) -> Option<ClosedTab> {
        self.items.pop()
    }
}

/// Moves a tab by ID while enforcing the pinned-tab region invariant.
/// Returns `true` if the tab order changed, or `false` on no-op / missing ID.
pub fn move_tab<T>(
    tabs: &mut Vec<T>,
    get_id: impl Fn(&T) -> u64,
    is_pinned: impl Fn(&T) -> bool,
    tab_id: u64,
    to_index: usize,
) -> bool {
    if tabs.len() <= 1 {
        return false;
    }
    let Some(from) = tabs.iter().position(|t| get_id(t) == tab_id) else {
        return false;
    };
    let pinned_count = tabs.iter().filter(|x| is_pinned(x)).count();
    let item_pinned = is_pinned(&tabs[from]);
    let clamped = if item_pinned {
        to_index.min(pinned_count.saturating_sub(1))
    } else {
        to_index.max(pinned_count).min(tabs.len() - 1)
    };
    if clamped == from {
        return false;
    }
    let item = tabs.remove(from);
    tabs.insert(clamped, item);
    true
}

/// Keeps pinned tabs grouped on the left and unpinned tabs grouped on the right.
#[allow(dead_code)]
pub fn reorder_with_pin_invariant<T>(
    items: &mut Vec<T>,
    is_pinned: impl Fn(&T) -> bool,
    from: usize,
    to: usize,
) {
    if from >= items.len() || items.is_empty() {
        return;
    }
    let pinned_count = items.iter().filter(|x| is_pinned(x)).count();
    let item_pinned = is_pinned(&items[from]);
    let item = items.remove(from);
    let max_idx = items.len();
    let clamped = if item_pinned {
        to.min(pinned_count.saturating_sub(1)).min(max_idx)
    } else {
        to.max(pinned_count).min(max_idx)
    };
    items.insert(clamped, item);
}

/// Returns IDs to close when selecting "Close other tabs" (preserves pinned tabs).
pub fn tab_ids_to_close_others(tabs: &[(u64, bool)], keep_id: u64) -> Vec<u64> {
    tabs.iter()
        .filter(|(id, pinned)| *id != keep_id && !*pinned)
        .map(|(id, _)| *id)
        .collect()
}

/// Returns IDs to close when selecting "Close tabs to the right" (preserves pinned tabs).
pub fn tab_ids_to_close_right(tabs: &[(u64, bool)], pivot_id: u64) -> Vec<u64> {
    let Some(pos) = tabs.iter().position(|(id, _)| *id == pivot_id) else {
        return Vec::new();
    };
    tabs[pos + 1..]
        .iter()
        .filter(|(_, pinned)| !*pinned)
        .map(|(id, _)| *id)
        .collect()
}

pub fn internal_to_real_url(input: &str) -> Option<String> {
    let lower = input.trim().to_ascii_lowercase();
    match lower.as_str() {
        "chromerust://newtab" | "chromerust://newtab/" | "rustyt://newtab" | "rustyt://newtab/" => {
            Some(NEWTAB_URL.to_string())
        }
        "chromerust://history"
        | "chromerust://history/"
        | "rustyt://history"
        | "rustyt://history/" => Some(format!("{INTERNAL_ORIGIN}/history")),
        "chromerust://bookmarks"
        | "chromerust://bookmarks/"
        | "rustyt://bookmarks"
        | "rustyt://bookmarks/" => Some(format!("{INTERNAL_ORIGIN}/bookmarks")),
        "chromerust://downloads"
        | "chromerust://downloads/"
        | "rustyt://downloads"
        | "rustyt://downloads/" => Some(format!("{INTERNAL_ORIGIN}/downloads")),
        "chromerust://settings"
        | "chromerust://settings/"
        | "rustyt://settings"
        | "rustyt://settings/" => Some(format!("{INTERNAL_ORIGIN}/settings")),
        _ => None,
    }
}

pub fn real_to_display_url(url: &str) -> String {
    let trimmed = url.trim();
    if let Some(rest) = trimmed
        .strip_prefix(INTERNAL_ORIGIN)
        .or_else(|| trimmed.strip_prefix("https://rustyt.internal"))
    {
        let path = rest.split(['?', '#']).next().unwrap_or("");
        return match path {
            "" | "/" | "/newtab" => NEWTAB_DISPLAY.to_string(),
            "/history" => HISTORY_DISPLAY.to_string(),
            "/bookmarks" => BOOKMARKS_DISPLAY.to_string(),
            "/downloads" => DOWNLOADS_DISPLAY.to_string(),
            "/settings" => SETTINGS_DISPLAY.to_string(),
            "/player" => PLAYER_DISPLAY.to_string(),
            _ => NEWTAB_DISPLAY.to_string(),
        };
    }
    trimmed.to_string()
}

pub fn is_internal_origin(source: &str) -> bool {
    let s = source.trim();
    s == INTERNAL_ORIGIN || s.starts_with("https://chromerust.internal/")
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            b => {
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}

pub fn resolve_omnibox_input(raw: &str, search_engine: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return NEWTAB_URL.to_string();
    }
    if let Some(internal) = internal_to_real_url(s) {
        return internal;
    }
    if s.starts_with("http://") || s.starts_with("https://") || s.starts_with("view-source:") {
        return s.to_string();
    }
    let lower = s.to_ascii_lowercase();
    let is_local = lower == "localhost"
        || lower.starts_with("localhost:")
        || lower.starts_with("localhost/")
        || lower.starts_with("127.0.0.1");
    if is_local {
        return format!("http://{s}");
    }
    let looks_like_host = !s.contains(' ') && s.contains('.') && !s.starts_with('.');
    if looks_like_host {
        return format!("https://{s}");
    }
    let q = percent_encode_query(s);
    match search_engine {
        "duckduckgo" => format!("https://duckduckgo.com/?q={q}"),
        "bing" => format!("https://www.bing.com/search?q={q}"),
        _ => format!("https://www.google.com/search?q={q}"),
    }
}

fn extract_host_and_path(uri: &str) -> (String, String) {
    let trimmed = uri.trim();
    let no_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let no_frag = no_scheme.split('#').next().unwrap_or("");
    let (auth, path_q) = match no_frag.find('/') {
        Some(idx) => (&no_frag[..idx], &no_frag[idx..]),
        None => (no_frag, ""),
    };
    let host = auth
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let path_q_lower = path_q.to_ascii_lowercase();
    (host, path_q_lower)
}

pub fn is_auth_domain(uri: &str) -> bool {
    let (host, path_q) = extract_host_and_path(uri);
    if matches!(
        host.as_str(),
        "accounts.google.com"
            | "accounts.youtube.com"
            | "appleid.apple.com"
            | "login.microsoftonline.com"
            | "login.live.com"
            | "login.yahoo.com"
            | "auth0.com"
            | "okta.com"
    ) || host.ends_with(".auth0.com")
        || host.ends_with(".okta.com")
        || host.starts_with("accounts.")
        || host.starts_with("login.")
    {
        return true;
    }
    if host == "github.com" && (path_q.starts_with("/login") || path_q.starts_with("/sessions")) {
        return true;
    }
    if (host == "facebook.com" || host == "www.facebook.com") && path_q.starts_with("/dialog") {
        return true;
    }
    path_q.contains("oauth")
        || path_q.contains("/signin")
        || path_q.contains("/sign-in")
        || path_q.contains("/authorize")
        || path_q.contains("/auth/")
        || path_q.starts_with("/login")
}

pub fn is_auth_or_popup_request(uri: &str, has_size: bool, has_position: bool) -> bool {
    if has_size || has_position {
        return true;
    }
    is_auth_domain(uri)
}

pub fn decide_startup_urls(
    settings: &BrowserSettings,
    saved: &[SessionTab],
    incognito: bool,
    cli_urls: &[String],
) -> (Vec<(String, bool)>, usize) {
    if !cli_urls.is_empty() {
        let resolved: Vec<(String, bool)> = cli_urls
            .iter()
            .map(|u| (resolve_omnibox_input(u, &settings.search_engine), false))
            .collect();
        return (resolved, 0);
    }

    if incognito {
        return (vec![(NEWTAB_URL.to_string(), false)], 0);
    }

    if settings.restore_session && !saved.is_empty() {
        let mut urls = Vec::with_capacity(saved.len());
        let mut active_idx = 0usize;
        for (i, st) in saved.iter().enumerate() {
            urls.push((
                resolve_omnibox_input(&st.url, &settings.search_engine),
                st.is_pinned,
            ));
            if st.is_active {
                active_idx = i;
            }
        }
        return (urls, active_idx);
    }

    let first = if settings.start_on_new_tab {
        NEWTAB_URL.to_string()
    } else {
        resolve_omnibox_input(&settings.homepage, &settings.search_engine)
    };
    (vec![(first, false)], 0)
}

struct PendingNewWindow {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

#[derive(Default)]
struct ComSlotStore {
    next_id: u64,
    env: Option<ICoreWebView2Environment>,
    controllers: HashMap<u64, ICoreWebView2Controller>,
    pending_windows: HashMap<u64, PendingNewWindow>,
    download_ops: HashMap<u64, ICoreWebView2DownloadOperation>,
}

impl ComSlotStore {
    fn alloc_id(&mut self) -> u64 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }
}

thread_local! {
    static COM_SLOTS: RefCell<ComSlotStore> = RefCell::new(ComSlotStore::default());
}

pub fn init_shared_environment(profile_dir: &Path) -> windows::core::Result<()> {
    let _ = std::fs::create_dir_all(profile_dir);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let data_dir = HSTRING::from(profile_dir.as_os_str());
    // Default options only: NO fake UA, NO --disable-web-security, NO automation flags.
    let options = CoreWebView2EnvironmentOptions::default();
    let (tx, rx) = mpsc::channel();
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &data_dir,
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |hr, env_opt| {
                    let res = hr.and_then(|()| {
                        env_opt.ok_or_else(|| {
                            windows::core::Error::from(windows::Win32::Foundation::E_POINTER)
                        })
                    });
                    let _ = tx.send(res);
                    Ok(())
                },
            )),
        )?;
    }
    let env = webview2_com::wait_with_pump(rx)
        .map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))??;
    COM_SLOTS.with(|s| {
        s.borrow_mut().env = Some(env);
    });
    Ok(())
}

pub fn shared_environment() -> Option<ICoreWebView2Environment> {
    COM_SLOTS.with(|s| s.borrow().env.clone())
}

pub fn create_tabs_host_hwnd(
    parent_hwnd: isize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> windows::core::Result<isize> {
    unsafe extern "system" fn host_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    let class_name = w!("CHROMERUST_TABS_HOST");
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let bg_brush = CreateSolidBrush(COLORREF(0x0017_1616));
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(host_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst.into(),
            hIcon: HICON::default(),
            hCursor: HCURSOR::default(),
            hbrBackground: bg_brush,
            lpszMenuName: PCWSTR::null(),
            lpszClassName: class_name,
            hIconSm: HICON::default(),
        };
        let _ = RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            x,
            y,
            w.max(0),
            h.max(0),
            Some(HWND(parent_hwnd as *mut _)),
            None,
            Some(hinst.into()),
            None,
        )?;
        Ok(hwnd.0 as isize)
    }
}

pub fn move_hwnd(hwnd: isize, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        let _ = SetWindowPos(
            HWND(hwnd as *mut _),
            None,
            x,
            y,
            w.max(0),
            h.max(0),
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
}

pub fn pick_folder_dialog(owner_hwnd: isize, title: &str) -> Option<String> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_PICKFOLDERS).ok()?;
        let ht = HSTRING::from(title);
        dialog.SetTitle(&ht).ok()?;
        if dialog.Show(Some(HWND(owner_hwnd as *mut _))).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = take_pwstr(pwstr);
        (!path.is_empty()).then_some(path)
    }
}

pub fn pick_html_file_dialog(owner_hwnd: isize) -> Option<String> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_FILEMUSTEXIST).ok()?;
        dialog.SetTitle(w!("Chọn tệp dấu trang HTML")).ok()?;
        let filters = [COMDLG_FILTERSPEC {
            pszName: w!("Tệp HTML dấu trang"),
            pszSpec: w!("*.html;*.htm"),
        }];
        let _ = dialog.SetFileTypes(&filters);
        if dialog.Show(Some(HWND(owner_hwnd as *mut _))).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = take_pwstr(pwstr);
        (!path.is_empty()).then_some(path)
    }
}

fn create_controller_async(
    env: &ICoreWebView2Environment,
    parent_hwnd: HWND,
    in_private: bool,
    on_done: impl FnOnce(Option<ICoreWebView2Controller>) + 'static,
) {
    let mut called = false;
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, ctrl| {
        if hr.is_ok() {
            on_done(ctrl);
        } else {
            on_done(None);
        }
        Ok(())
    }));

    unsafe {
        if let Ok(env10) = env.cast::<ICoreWebView2Environment10>() {
            if let Ok(opts) = env10.CreateCoreWebView2ControllerOptions() {
                let _ = opts.SetIsInPrivateModeEnabled(in_private);
                if env10
                    .CreateCoreWebView2ControllerWithOptions(parent_hwnd, &opts, &handler)
                    .is_ok()
                {
                    called = true;
                }
            }
        }
        if !called {
            let _ = env.CreateCoreWebView2Controller(parent_hwnd, &handler);
        }
    }
}

fn configure_common_settings(controller: &ICoreWebView2Controller, webview: &ICoreWebView2) {
    unsafe {
        if let Ok(c2) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                R: 0x16,
                G: 0x16,
                B: 0x17,
                A: 0xFF,
            });
        }
        if let Ok(settings) = webview.Settings() {
            let _ = settings.SetAreDefaultContextMenusEnabled(true);
            let _ = settings.SetIsBuiltInErrorPageEnabled(true);
            let _ = settings.SetAreDevToolsEnabled(true);
            let _ = settings.SetIsStatusBarEnabled(true);
            let _ = settings.SetIsZoomControlEnabled(true);
            let _ = settings.SetIsWebMessageEnabled(true);
            if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                let _ = s4.SetIsPasswordAutosaveEnabled(true);
                let _ = s4.SetIsGeneralAutofillEnabled(true);
            }
        }
        if let Ok(wv13) = webview.cast::<ICoreWebView2_13>() {
            if let Ok(profile) = wv13.Profile() {
                let _ = profile.SetPreferredColorScheme(COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK);
            }
        }
    }
}

fn map_shortcut(vk: u32, overlay_open: bool) -> Option<BrowserShortcut> {
    // Never touch IME composition key (essential for Vietnamese Telex/VNI).
    if vk == 0xE5 {
        return None;
    }

    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 };
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 };
    let alt = unsafe { GetKeyState(VK_MENU.0 as i32) < 0 };

    if vk == 0x1B && !ctrl && !alt && !shift && overlay_open {
        return Some(BrowserShortcut::EscapeOverlay);
    }
    if vk == 0x74 && !alt {
        return Some(if ctrl {
            BrowserShortcut::HardReload
        } else {
            BrowserShortcut::Reload
        });
    }
    if vk == 0x7A && !ctrl && !alt && !shift {
        return Some(BrowserShortcut::ToggleFullscreen);
    }
    if vk == 0x7B && !ctrl && !alt && !shift {
        return Some(BrowserShortcut::OpenDevTools);
    }
    if alt && !ctrl && !shift {
        return match vk {
            0x25 => Some(BrowserShortcut::GoBack),
            0x27 => Some(BrowserShortcut::GoForward),
            0x44 => Some(BrowserShortcut::FocusOmnibox),
            _ => None,
        };
    }
    if ctrl && !alt {
        if vk == 0x09 {
            return Some(if shift {
                BrowserShortcut::PrevTab
            } else {
                BrowserShortcut::NextTab
            });
        }
        if !shift {
            return match vk {
                0x54 => Some(BrowserShortcut::NewTab),
                0x57 => Some(BrowserShortcut::CloseTab),
                0x4C => Some(BrowserShortcut::FocusOmnibox),
                0x52 => Some(BrowserShortcut::Reload),
                0x44 => Some(BrowserShortcut::ToggleBookmark),
                0x48 => Some(BrowserShortcut::OpenHistory),
                0x4A => Some(BrowserShortcut::OpenDownloads),
                0x46 => Some(BrowserShortcut::FindInPage),
                0x4E => Some(BrowserShortcut::NewWindow),
                0x50 => Some(BrowserShortcut::PrintPage),
                0x53 => Some(BrowserShortcut::SavePage),
                0x55 => Some(BrowserShortcut::ViewSource),
                0xBB | 0x6B => Some(BrowserShortcut::ZoomIn),
                0xBD | 0x6D => Some(BrowserShortcut::ZoomOut),
                0x30 | 0x60 => Some(BrowserShortcut::ZoomReset),
                0x31..=0x39 => Some(BrowserShortcut::SelectTab((vk - 0x31) as usize)),
                _ => None,
            };
        } else {
            return match vk {
                0x54 => Some(BrowserShortcut::ReopenClosedTab),
                0x52 => Some(BrowserShortcut::HardReload),
                0x4F => Some(BrowserShortcut::OpenBookmarks),
                0x42 => Some(BrowserShortcut::ToggleBookmarksBar),
                0x49 => Some(BrowserShortcut::OpenDevTools),
                0x4E => Some(BrowserShortcut::NewIncognitoWindow),
                0xBB | 0x6B => Some(BrowserShortcut::ZoomIn),
                _ => None,
            };
        }
    }
    None
}

fn attach_accelerator_handler(
    controller: &ICoreWebView2Controller,
    window_id: WindowId,
    overlay_open: Arc<AtomicBool>,
    proxy: EventLoopProxy<BrowserEvent>,
) {
    let mut token = 0i64;
    unsafe {
        let _ = controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                args.KeyEventKind(&mut kind)?;
                if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                    && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
                {
                    return Ok(());
                }
                let mut vk = 0u32;
                args.VirtualKey(&mut vk)?;
                if let Some(shortcut) = map_shortcut(vk, overlay_open.load(Ordering::Relaxed)) {
                    let _ = args.SetHandled(true);
                    let _ = proxy.send_event(BrowserEvent::Shortcut {
                        window_id,
                        shortcut,
                    });
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

fn attach_new_window_handler(
    webview: &ICoreWebView2,
    window_id: WindowId,
    in_private: bool,
    proxy: EventLoopProxy<BrowserEvent>,
) {
    let mut token = 0i64;
    unsafe {
        let _ = webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri_ptr = PWSTR::null();
                args.Uri(&mut uri_ptr)?;
                let uri = take_pwstr(uri_ptr);

                let mut has_size = BOOL(0);
                let mut has_pos = BOOL(0);
                let mut width = None;
                let mut height = None;
                let mut left = None;
                let mut top = None;

                if let Ok(feat) = args.WindowFeatures() {
                    let _ = feat.HasSize(&mut has_size);
                    if has_size.as_bool() {
                        let (mut w, mut h) = (0u32, 0u32);
                        let _ = feat.Width(&mut w);
                        let _ = feat.Height(&mut h);
                        if w > 0 && h > 0 {
                            width = Some(w.clamp(320, 1400));
                            height = Some(h.clamp(320, 1000));
                        }
                    }
                    let _ = feat.HasPosition(&mut has_pos);
                    if has_pos.as_bool() {
                        let (mut l, mut t) = (0u32, 0u32);
                        let _ = feat.Left(&mut l);
                        let _ = feat.Top(&mut t);
                        left = Some(l as i32);
                        top = Some(t as i32);
                    }
                }

                if is_auth_or_popup_request(&uri, has_size.as_bool(), has_pos.as_bool()) {
                    let deferral = args.GetDeferral()?;
                    let slot = COM_SLOTS.with(|s| {
                        let mut store = s.borrow_mut();
                        let id = store.alloc_id();
                        store
                            .pending_windows
                            .insert(id, PendingNewWindow { args: args.clone(), deferral });
                        id
                    });
                    let _ = proxy.send_event(BrowserEvent::OAuthPopupRequested {
                        parent_window_id: window_id,
                        deferral_slot: slot,
                        url: uri,
                        width,
                        height,
                        left,
                        top,
                        in_private,
                    });
                } else {
                    let _ = args.SetHandled(true);
                    if !uri.is_empty() {
                        let _ = proxy.send_event(BrowserEvent::OpenNewTab {
                            window_id,
                            url: uri,
                            activate: true,
                        });
                    }
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

fn add_custom_menu_item(
    env9: &ICoreWebView2Environment9,
    items: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2ContextMenuItemCollection,
    insert_at: &mut u32,
    label: &str,
    action: &'static str,
    payload: String,
    window_id: WindowId,
    tab_id: u64,
    proxy: &EventLoopProxy<BrowserEvent>,
) {
    let hlabel = HSTRING::from(label);
    let Ok(item) = (unsafe {
        env9.CreateContextMenuItem(
            &hlabel,
            None::<&IStream>,
            COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
        )
    }) else {
        return;
    };
    let mut tok = 0i64;
    let p_clone = proxy.clone();
    unsafe {
        let _ = item.add_CustomItemSelected(
            &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                let _ = p_clone.send_event(BrowserEvent::ContextMenuAction {
                    window_id,
                    tab_id,
                    action: action.to_string(),
                    payload: payload.clone(),
                });
                Ok(())
            })),
            &mut tok,
        );
        if items.InsertValueAtIndex(*insert_at, &item).is_ok() {
            *insert_at += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn attach_tab_handlers(
    controller: &ICoreWebView2Controller,
    webview: &ICoreWebView2,
    owner_hwnd: isize,
    window_id: WindowId,
    tab_id: u64,
    in_private: bool,
    overlay_open: Arc<AtomicBool>,
    dl_dir_shared: Arc<Mutex<std::path::PathBuf>>,
    adblock: Arc<AdblockState>,
    proxy: EventLoopProxy<BrowserEvent>,
) {
    let current_url_shared = Arc::new(Mutex::new(String::new()));
    let mut token = 0i64;
    unsafe {
        // Intercept internal pages + optional lightweight ad/tracker blocking
        let filter = w!("*");
        let _ = webview.AddWebResourceRequestedFilter(filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
        if let Some(env) = shared_environment() {
            let cur_u = current_url_shared.clone();
            let ab = adblock.clone();
            let _ = webview.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let Ok(req) = args.Request() else { return Ok(()) };
                    let mut uri_ptr = PWSTR::null();
                    req.Uri(&mut uri_ptr)?;
                    let uri = take_pwstr(uri_ptr);
                    if is_internal_origin(&uri) {
                        if let Some(rest) = uri.strip_prefix(INTERNAL_ORIGIN) {
                            let path_only = rest.split(['?', '#']).next().unwrap_or("");
                            if path_only == "/player" {
                                let html = extract_query_param(&uri, "token")
                                    .and_then(|tok| lookup_local_media(tok).map(|p| build_player_html(tok, &p)))
                                    .unwrap_or_else(|| "<!doctype html><html><body style='background:#161617;color:#ECECED;font-family:Segoe UI,sans-serif;padding:24px'>Không tìm thấy tệp video.</body></html>".to_string());
                                if let Some(stream) = SHCreateMemStream(Some(html.as_bytes())) {
                                    let headers = w!("Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store");
                                    if let Ok(resp) = env.CreateWebResourceResponse(&stream, 200, w!("OK"), headers) {
                                        let _ = args.SetResponse(&resp);
                                    }
                                }
                                return Ok(());
                            }
                            if path_only == "/media" {
                                let Some(path) = extract_query_param(&uri, "token").and_then(lookup_local_media) else {
                                    return Ok(());
                                };
                                let Ok(mut file) = std::fs::File::open(&path) else {
                                    return Ok(());
                                };
                                let Ok(meta) = file.metadata() else {
                                    return Ok(());
                                };
                                let total = meta.len();
                                let mime = media_mime_type(&path);
                                let range_hdr = req.Headers().ok().and_then(|h| {
                                    let mut ptr = PWSTR::null();
                                    h.GetHeader(w!("Range"), &mut ptr).ok()?;
                                    Some(take_pwstr(ptr))
                                });
                                use std::io::{Read, Seek, SeekFrom};
                                let (status_code, reason, bytes, header_str) = if let Some((start, end)) = range_hdr.as_deref().and_then(|r| parse_http_range(r, total)) {
                                    let chunk_len = (end - start + 1) as usize;
                                    let mut buf = vec![0u8; chunk_len];
                                    if file.seek(SeekFrom::Start(start)).is_ok() {
                                        let n = file.read(&mut buf).unwrap_or(0);
                                        buf.truncate(n);
                                    }
                                    let blen = buf.len();
                                    let actual_end = start.saturating_add(blen.saturating_sub(1) as u64);
                                    (
                                        206,
                                        "Partial Content",
                                        buf,
                                        format!("Content-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{actual_end}/{total}\r\nContent-Length: {blen}\r\nCache-Control: no-store"),
                                    )
                                } else {
                                    let cap = (total as usize).min(64 * 1024 * 1024);
                                    let mut buf = vec![0u8; cap];
                                    let n = file.read(&mut buf).unwrap_or(0);
                                    buf.truncate(n);
                                    (
                                        200,
                                        "OK",
                                        buf,
                                        format!("Content-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {n}\r\nCache-Control: no-store"),
                                    )
                                };
                                if let Some(stream) = SHCreateMemStream(Some(&bytes)) {
                                    let h_reason = HSTRING::from(reason);
                                    let h_headers = HSTRING::from(header_str);
                                    if let Ok(resp) = env.CreateWebResourceResponse(&stream, status_code, &h_reason, &h_headers) {
                                        let _ = args.SetResponse(&resp);
                                    }
                                }
                                return Ok(());
                            }
                        }
                        let Some(stream) = SHCreateMemStream(Some(PAGES_HTML.as_bytes())) else {
                            return Ok(());
                        };
                        let headers =
                            w!("Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store");
                        if let Ok(resp) = env.CreateWebResourceResponse(&stream, 200, w!("OK"), headers)
                        {
                            let _ = args.SetResponse(&resp);
                        }
                        return Ok(());
                    }

                    if ab.enabled.load(Ordering::Relaxed) {
                        let tab_url = cur_u.lock().map(|g| g.clone()).unwrap_or_default();
                        let tab_host = extract_host(&tab_url);
                        if !tab_url.is_empty()
                            && !is_internal_origin(&tab_url)
                            && !is_auth_domain(&tab_url)
                            && !ab.is_whitelisted(&tab_host)
                            && is_ad_or_tracker_url(&uri)
                        {
                            if let Some(empty) = SHCreateMemStream(Some(&[])) {
                                if let Ok(resp) = env.CreateWebResourceResponse(
                                    &empty,
                                    204,
                                    w!("No Content"),
                                    w!("Cache-Control: no-store"),
                                ) {
                                    let _ = args.SetResponse(&resp);
                                }
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );
        }

        // Enhanced right-click context menu (preserves default WebView2 items)
        if let Ok(wv11) = webview.cast::<ICoreWebView2_11>() {
            let p_ctx = proxy.clone();
            let cur_u = current_url_shared.clone();
            let _ = wv11.add_ContextMenuRequested(
                &ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let Some(env) = shared_environment() else {
                        return Ok(());
                    };
                    let Ok(env9) = env.cast::<ICoreWebView2Environment9>() else {
                        return Ok(());
                    };
                    let Ok(items) = args.MenuItems() else {
                        return Ok(());
                    };
                    let Ok(target) = args.ContextMenuTarget() else {
                        return Ok(());
                    };

                    let mut idx = 0u32;

                    let mut has_sel = BOOL(0);
                    let _ = target.HasSelection(&mut has_sel);
                    if has_sel.as_bool() {
                        let mut ptr = PWSTR::null();
                        if target.SelectionText(&mut ptr).is_ok() {
                            let sel = take_pwstr(ptr).trim().to_string();
                            if !sel.is_empty() {
                                add_custom_menu_item(
                                    &env9,
                                    &items,
                                    &mut idx,
                                    "Tìm kiếm văn bản đã chọn",
                                    "search_selection",
                                    sel,
                                    window_id,
                                    tab_id,
                                    &p_ctx,
                                );
                            }
                        }
                    }

                    let mut has_link = BOOL(0);
                    let _ = target.HasLinkUri(&mut has_link);
                    if has_link.as_bool() {
                        let mut ptr = PWSTR::null();
                        if target.LinkUri(&mut ptr).is_ok() {
                            let link = take_pwstr(ptr);
                            if !link.is_empty() {
                                add_custom_menu_item(
                                    &env9,
                                    &items,
                                    &mut idx,
                                    "Mở liên kết trong tab mới",
                                    "open_link_tab",
                                    link.clone(),
                                    window_id,
                                    tab_id,
                                    &p_ctx,
                                );
                                add_custom_menu_item(
                                    &env9,
                                    &items,
                                    &mut idx,
                                    "Mở liên kết trong cửa sổ mới",
                                    "open_link_window",
                                    link.clone(),
                                    window_id,
                                    tab_id,
                                    &p_ctx,
                                );
                                add_custom_menu_item(
                                    &env9,
                                    &items,
                                    &mut idx,
                                    "Mở liên kết trong cửa sổ ẩn danh",
                                    "open_link_incognito",
                                    link.clone(),
                                    window_id,
                                    tab_id,
                                    &p_ctx,
                                );
                                add_custom_menu_item(
                                    &env9,
                                    &items,
                                    &mut idx,
                                    "Sao chép địa chỉ liên kết",
                                    "copy_text",
                                    link,
                                    window_id,
                                    tab_id,
                                    &p_ctx,
                                );
                            }
                        }
                    }

                    let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND::default();
                    let _ = target.Kind(&mut kind);
                    let mut has_src = BOOL(0);
                    let _ = target.HasSourceUri(&mut has_src);
                    if kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE && has_src.as_bool() {
                        let mut ptr = PWSTR::null();
                        if target.SourceUri(&mut ptr).is_ok() {
                            let src = take_pwstr(ptr);
                            if !src.is_empty() {
                                add_custom_menu_item(
                                    &env9,
                                    &items,
                                    &mut idx,
                                    "Mở hình ảnh trong tab mới",
                                    "open_link_tab",
                                    src.clone(),
                                    window_id,
                                    tab_id,
                                    &p_ctx,
                                );
                                add_custom_menu_item(
                                    &env9,
                                    &items,
                                    &mut idx,
                                    "Lưu hình ảnh...",
                                    "save_image",
                                    src,
                                    window_id,
                                    tab_id,
                                    &p_ctx,
                                );
                            }
                        }
                    }

                    let tab_url = cur_u.lock().map(|g| g.clone()).unwrap_or_default();
                    if yt::extract_video_id(&tab_url).is_some() {
                        add_custom_menu_item(
                            &env9,
                            &items,
                            &mut idx,
                            "Tải video/thumbnail YouTube này",
                            "open_yt_popover",
                            tab_url,
                            window_id,
                            tab_id,
                            &p_ctx,
                        );
                    }

                    if idx > 0 {
                        if let Ok(sep) = env9.CreateContextMenuItem(
                            w!(""),
                            None::<&IStream>,
                            COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
                        ) {
                            let _ = items.InsertValueAtIndex(idx, &sep);
                        }
                    }

                    Ok(())
                })),
                &mut token,
            );
        }

        // STRICT IPC origin isolation: external web pages cannot send privileged commands.
        let p_ipc = proxy.clone();
        let _ = webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut src_ptr = PWSTR::null();
                args.Source(&mut src_ptr)?;
                let src = take_pwstr(src_ptr);
                if !is_internal_origin(&src) {
                    return Ok(());
                }
                let mut msg_ptr = PWSTR::null();
                if args.TryGetWebMessageAsString(&mut msg_ptr).is_ok() {
                    let raw = take_pwstr(msg_ptr);
                    let _ = p_ipc.send_event(BrowserEvent::InternalPageIpc {
                        window_id,
                        tab_id,
                        raw,
                    });
                }
                Ok(())
            })),
            &mut token,
        );

        let p_start = proxy.clone();
        let cur_start = current_url_shared.clone();
        let _ = webview.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri_ptr = PWSTR::null();
                args.Uri(&mut uri_ptr)?;
                let url = take_pwstr(uri_ptr);
                if let Ok(mut g) = cur_start.lock() {
                    *g = url.clone();
                }
                let _ = p_start.send_event(BrowserEvent::TabNavStarting {
                    window_id,
                    tab_id,
                    url,
                });
                Ok(())
            })),
            &mut token,
        );

        let p_src = proxy.clone();
        let cur_src = current_url_shared.clone();
        let _ = webview.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else { return Ok(()) };
                let mut uri_ptr = PWSTR::null();
                wv.Source(&mut uri_ptr)?;
                let url = take_pwstr(uri_ptr);
                if let Ok(mut g) = cur_src.lock() {
                    *g = url.clone();
                }
                let _ = p_src.send_event(BrowserEvent::TabSourceChanged {
                    window_id,
                    tab_id,
                    url,
                });
                Ok(())
            })),
            &mut token,
        );

        let p_done = proxy.clone();
        let cur_done = current_url_shared;
        let _ = webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |wv, args| {
                let Some(wv) = wv else { return Ok(()) };
                let mut ok = BOOL(0);
                if let Some(a) = args {
                    let _ = a.IsSuccess(&mut ok);
                }
                let mut uri_ptr = PWSTR::null();
                wv.Source(&mut uri_ptr)?;
                let url = take_pwstr(uri_ptr);
                if let Ok(mut g) = cur_done.lock() {
                    *g = url.clone();
                }
                let _ = p_done.send_event(BrowserEvent::TabNavCompleted {
                    window_id,
                    tab_id,
                    url,
                    success: ok.as_bool(),
                });
                Ok(())
            })),
            &mut token,
        );

        let p_hist = proxy.clone();
        let _ = webview.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else { return Ok(()) };
                let mut back = BOOL(0);
                let mut fwd = BOOL(0);
                let _ = wv.CanGoBack(&mut back);
                let _ = wv.CanGoForward(&mut fwd);
                let _ = p_hist.send_event(BrowserEvent::TabHistoryChanged {
                    window_id,
                    tab_id,
                    can_back: back.as_bool(),
                    can_forward: fwd.as_bool(),
                });
                Ok(())
            })),
            &mut token,
        );

        let p_title = proxy.clone();
        let _ = webview.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else { return Ok(()) };
                let mut title_ptr = PWSTR::null();
                wv.DocumentTitle(&mut title_ptr)?;
                let title = take_pwstr(title_ptr);
                let _ = p_title.send_event(BrowserEvent::TabTitleChanged {
                    window_id,
                    tab_id,
                    title,
                });
                Ok(())
            })),
            &mut token,
        );

        let p_fs = proxy.clone();
        let _ = webview.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |wv, _| {
                let Some(wv) = wv else { return Ok(()) };
                let mut fs = BOOL(0);
                let _ = wv.ContainsFullScreenElement(&mut fs);
                let _ = p_fs.send_event(BrowserEvent::TabFullscreenChanged {
                    window_id,
                    tab_id,
                    fullscreen: fs.as_bool(),
                });
                Ok(())
            })),
            &mut token,
        );

        let _ = webview.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DEFAULT);
                }
                Ok(())
            })),
            &mut token,
        );

        let p_close = proxy.clone();
        let _ = webview.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                let _ = p_close.send_event(BrowserEvent::TabCloseRequested { window_id, tab_id });
                Ok(())
            })),
            &mut token,
        );

        if let Ok(wv8) = webview.cast::<ICoreWebView2_8>() {
            let p_audio = proxy.clone();
            let _ = wv8.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |wv, _| {
                    let Some(wv) = wv else { return Ok(()) };
                    let mut playing = BOOL(0);
                    if let Ok(w8) = wv.cast::<ICoreWebView2_8>() {
                        let _ = w8.IsDocumentPlayingAudio(&mut playing);
                    }
                    let _ = p_audio.send_event(BrowserEvent::TabAudioChanged {
                        window_id,
                        tab_id,
                        playing: playing.as_bool(),
                    });
                    Ok(())
                })),
                &mut token,
            );
            let p_mute = proxy.clone();
            let _ = wv8.add_IsMutedChanged(
                &IsMutedChangedEventHandler::create(Box::new(move |wv, _| {
                    let Some(wv) = wv else { return Ok(()) };
                    let mut muted = BOOL(0);
                    if let Ok(w8) = wv.cast::<ICoreWebView2_8>() {
                        let _ = w8.IsMuted(&mut muted);
                    }
                    let _ = p_mute.send_event(BrowserEvent::TabMutedChanged {
                        window_id,
                        tab_id,
                        muted: muted.as_bool(),
                    });
                    Ok(())
                })),
                &mut token,
            );
        }

        if let Ok(wv15) = webview.cast::<ICoreWebView2_15>() {
            let p_fav = proxy.clone();
            let _ = wv15.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |wv, _| {
                    let Some(wv) = wv else { return Ok(()) };
                    if let Ok(w15) = wv.cast::<ICoreWebView2_15>() {
                        let mut ptr = PWSTR::null();
                        if w15.FaviconUri(&mut ptr).is_ok() {
                            let favicon_url = take_pwstr(ptr);
                            let _ = p_fav.send_event(BrowserEvent::TabFaviconChanged {
                                window_id,
                                tab_id,
                                favicon_url,
                            });
                        }
                    }
                    Ok(())
                })),
                &mut token,
            );
        }

        if let Ok(wv4) = webview.cast::<ICoreWebView2_4>() {
            let p_dl = proxy.clone();
            let _ = wv4.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let op = args.DownloadOperation()?;
                    let mut uri_ptr = PWSTR::null();
                    op.Uri(&mut uri_ptr)?;
                    let url = take_pwstr(uri_ptr);

                    let mut orig_path_ptr = PWSTR::null();
                    let orig_name = if args.ResultFilePath(&mut orig_path_ptr).is_ok() {
                        let full = take_pwstr(orig_path_ptr);
                        Path::new(&full)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("download")
                            .to_string()
                    } else {
                        "download".to_string()
                    };

                    let out_dir = dl_dir_shared
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_else(|_| yt::download_dir());
                    let _ = std::fs::create_dir_all(&out_dir);

                    let stem_raw = Path::new(&orig_name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("download");
                    let ext = Path::new(&orig_name)
                        .extension()
                        .and_then(|s| s.to_str())
                        .unwrap_or("");
                    let stem = yt::sanitize_filename(stem_raw);
                    let suggested_name = if ext.is_empty() {
                        stem
                    } else {
                        format!("{stem}.{ext}")
                    };

                    let Some(final_path) =
                        crate::shell_io::save_file_dialog(owner_hwnd, &out_dir, &suggested_name)
                    else {
                        let _ = args.SetCancel(true);
                        let _ = args.SetHandled(true);
                        return Ok(());
                    };
                    if let Some(parent) = final_path.parent() {
                        if !crate::shell_io::confirm_disk_space_if_low(owner_hwnd, parent) {
                            let _ = args.SetCancel(true);
                            let _ = args.SetHandled(true);
                            return Ok(());
                        }
                        if let Ok(mut g) = dl_dir_shared.lock() {
                            *g = parent.to_path_buf();
                        }
                    }
                    let final_path_str = final_path.to_string_lossy().into_owned();
                    let final_filename = final_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(&orig_name)
                        .to_string();

                    let target_h = HSTRING::from(final_path.as_os_str());
                    let _ = args.SetResultFilePath(&target_h);
                    let _ = args.SetHandled(true);

                    let mut total = 0i64;
                    let total_bytes = if op.TotalBytesToReceive(&mut total).is_ok() && total > 0 {
                        Some(total as u64)
                    } else {
                        None
                    };

                    let dl_slot = COM_SLOTS.with(|s| {
                        let mut store = s.borrow_mut();
                        let id = store.alloc_id();
                        store.download_ops.insert(id, op.clone());
                        id
                    });

                    let _ = p_dl.send_event(BrowserEvent::WebDownloadStarted {
                        window_id,
                        dl_slot,
                        url,
                        filename: final_filename,
                        path: final_path_str.clone(),
                        total_bytes,
                    });

                    let last_emit = std::rc::Rc::new(RefCell::new(
                        Instant::now()
                            .checked_sub(DOWNLOAD_THROTTLE)
                            .unwrap_or_else(Instant::now),
                    ));

                    let mut t1 = 0i64;
                    let p_bytes = p_dl.clone();
                    let path_b = final_path_str.clone();
                    let emit_b = last_emit.clone();
                    let _ = op.add_BytesReceivedChanged(
                        &BytesReceivedChangedEventHandler::create(Box::new(move |op_opt, _| {
                            let Some(d) = op_opt else { return Ok(()) };
                            if emit_b.borrow().elapsed() < DOWNLOAD_THROTTLE {
                                return Ok(());
                            }
                            *emit_b.borrow_mut() = Instant::now();
                            let mut recv = 0i64;
                            let mut tot = 0i64;
                            let _ = d.BytesReceived(&mut recv);
                            let total_b = if d.TotalBytesToReceive(&mut tot).is_ok() && tot > 0 {
                                Some(tot as u64)
                            } else {
                                None
                            };
                            let _ = p_bytes.send_event(BrowserEvent::WebDownloadProgress {
                                dl_slot,
                                state: "downloading".to_string(),
                                downloaded_bytes: recv.max(0) as u64,
                                total_bytes: total_b,
                                path: path_b.clone(),
                            });
                            Ok(())
                        })),
                        &mut t1,
                    );

                    let mut t2 = 0i64;
                    let p_state = p_dl.clone();
                    let path_s = final_path_str;
                    let _ = op.add_StateChanged(
                        &StateChangedEventHandler::create(Box::new(move |op_opt, _| {
                            let Some(d) = op_opt else { return Ok(()) };
                            let mut st = COREWEBVIEW2_DOWNLOAD_STATE::default();
                            d.State(&mut st)?;
                            let mut recv = 0i64;
                            let mut tot = 0i64;
                            let _ = d.BytesReceived(&mut recv);
                            let total_b = if d.TotalBytesToReceive(&mut tot).is_ok() && tot > 0 {
                                Some(tot as u64)
                            } else {
                                None
                            };
                            let mut can_res = BOOL(0);
                            if st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                                let _ = d.CanResume(&mut can_res);
                            }
                            let state_str = match st {
                                COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED => {
                                    let p = Path::new(&path_s);
                                    let ok_file = p.is_file()
                                        && std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false);
                                    if ok_file { "done" } else { "error" }
                                }
                                COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED if can_res.as_bool() => {
                                    "paused"
                                }
                                COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED => "cancelled",
                                COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS => "downloading",
                                _ => "downloading",
                            };
                            let _ = p_state.send_event(BrowserEvent::WebDownloadProgress {
                                dl_slot,
                                state: state_str.to_string(),
                                downloaded_bytes: recv.max(0) as u64,
                                total_bytes: total_b,
                                path: path_s.clone(),
                            });
                            if matches!(state_str, "done" | "cancelled" | "error") {
                                COM_SLOTS.with(|s| {
                                    s.borrow_mut().download_ops.remove(&dl_slot);
                                });
                            }
                            Ok(())
                        })),
                        &mut t2,
                    );

                    Ok(())
                })),
                &mut token,
            );
        }

        if let Ok(wv28) = webview.cast::<ICoreWebView2_28>() {
            if let Ok(finder) = wv28.Find() {
                let p_f1 = proxy.clone();
                let mut tf1 = 0i64;
                let _ = finder.add_MatchCountChanged(
                    &FindMatchCountChangedEventHandler::create(Box::new(move |f_opt, _| {
                        let Some(f) = f_opt else { return Ok(()) };
                        let (mut idx, mut cnt) = (-1i32, 0i32);
                        let _ = f.ActiveMatchIndex(&mut idx);
                        let _ = f.MatchCount(&mut cnt);
                        let _ = p_f1.send_event(BrowserEvent::FindUpdated {
                            window_id,
                            tab_id,
                            active_index: idx,
                            match_count: cnt,
                        });
                        Ok(())
                    })),
                    &mut tf1,
                );
                let p_f2 = proxy.clone();
                let mut tf2 = 0i64;
                let _ = finder.add_ActiveMatchIndexChanged(
                    &FindActiveMatchIndexChangedEventHandler::create(Box::new(move |f_opt, _| {
                        let Some(f) = f_opt else { return Ok(()) };
                        let (mut idx, mut cnt) = (-1i32, 0i32);
                        let _ = f.ActiveMatchIndex(&mut idx);
                        let _ = f.MatchCount(&mut cnt);
                        let _ = p_f2.send_event(BrowserEvent::FindUpdated {
                            window_id,
                            tab_id,
                            active_index: idx,
                            match_count: cnt,
                        });
                        Ok(())
                    })),
                    &mut tf2,
                );
            }
        }
    }

    attach_new_window_handler(webview, window_id, in_private, proxy.clone());
    attach_accelerator_handler(controller, window_id, overlay_open, proxy);
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_tab_controller(
    host_hwnd: isize,
    window_id: WindowId,
    tab_id: u64,
    in_private: bool,
    overlay_open: Arc<AtomicBool>,
    dl_dir_shared: Arc<Mutex<std::path::PathBuf>>,
    adblock: Arc<AdblockState>,
    proxy: EventLoopProxy<BrowserEvent>,
) {
    let Some(env) = shared_environment() else {
        let _ = proxy.send_event(BrowserEvent::TabReady {
            window_id,
            tab_id,
            ok: false,
        });
        return;
    };

    create_controller_async(
        &env,
        HWND(host_hwnd as *mut _),
        in_private,
        move |ctrl_opt| {
            let Some(controller) = ctrl_opt else {
                let _ = proxy.send_event(BrowserEvent::TabReady {
                    window_id,
                    tab_id,
                    ok: false,
                });
                return;
            };

            let Ok(webview) = (unsafe { controller.CoreWebView2() }) else {
                let _ = proxy.send_event(BrowserEvent::TabReady {
                    window_id,
                    tab_id,
                    ok: false,
                });
                return;
            };

            unsafe {
                let _ = controller.SetIsVisible(false);
            }
            configure_common_settings(&controller, &webview);
            attach_tab_handlers(
                &controller,
                &webview,
                host_hwnd,
                window_id,
                tab_id,
                in_private,
                overlay_open,
                dl_dir_shared,
                adblock,
                proxy.clone(),
            );

            COM_SLOTS.with(|s| {
                s.borrow_mut().controllers.insert(tab_id, controller);
            });
            let _ = proxy.send_event(BrowserEvent::TabReady {
                window_id,
                tab_id,
                ok: true,
            });
        },
    );
}

pub fn spawn_popup_controller(
    popup_hwnd: isize,
    popup_window_id: WindowId,
    deferral_slot: u64,
    in_private: bool,
    proxy: EventLoopProxy<BrowserEvent>,
) {
    let Some(env) = shared_environment() else {
        complete_pending_window(deferral_slot, None);
        let _ = proxy.send_event(BrowserEvent::PopupReady {
            popup_window_id,
            deferral_slot,
            ok: false,
        });
        return;
    };

    create_controller_async(
        &env,
        HWND(popup_hwnd as *mut _),
        in_private,
        move |ctrl_opt| {
            let Some(controller) = ctrl_opt else {
                complete_pending_window(deferral_slot, None);
                let _ = proxy.send_event(BrowserEvent::PopupReady {
                    popup_window_id,
                    deferral_slot,
                    ok: false,
                });
                return;
            };
            let Ok(webview) = (unsafe { controller.CoreWebView2() }) else {
                complete_pending_window(deferral_slot, None);
                let _ = proxy.send_event(BrowserEvent::PopupReady {
                    popup_window_id,
                    deferral_slot,
                    ok: false,
                });
                return;
            };

            configure_common_settings(&controller, &webview);
            unsafe {
                let mut token = 0i64;
                let p_t = proxy.clone();
                let _ = webview.add_DocumentTitleChanged(
                    &DocumentTitleChangedEventHandler::create(Box::new(move |wv, _| {
                        let Some(wv) = wv else { return Ok(()) };
                        let mut ptr = PWSTR::null();
                        wv.DocumentTitle(&mut ptr)?;
                        let title = take_pwstr(ptr);
                        let _ = p_t.send_event(BrowserEvent::PopupTitleChanged {
                            popup_window_id,
                            title,
                        });
                        Ok(())
                    })),
                    &mut token,
                );
                let p_c = proxy.clone();
                let _ = webview.add_WindowCloseRequested(
                    &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                        let _ = p_c.send_event(BrowserEvent::ClosePopupWindow(popup_window_id));
                        Ok(())
                    })),
                    &mut token,
                );
            }
            attach_new_window_handler(&webview, popup_window_id, in_private, proxy.clone());

            COM_SLOTS.with(|s| {
                s.borrow_mut()
                    .controllers
                    .insert(popup_controller_slot(deferral_slot), controller);
            });

            complete_pending_window(deferral_slot, Some(&webview));
            let _ = proxy.send_event(BrowserEvent::PopupReady {
                popup_window_id,
                deferral_slot,
                ok: true,
            });
        },
    );
}

pub fn popup_controller_slot(deferral_slot: u64) -> u64 {
    (1u64 << 63) | deferral_slot
}

pub fn complete_pending_window(deferral_slot: u64, webview: Option<&ICoreWebView2>) {
    let pending = COM_SLOTS.with(|s| s.borrow_mut().pending_windows.remove(&deferral_slot));
    if let Some(p) = pending {
        unsafe {
            if let Some(wv) = webview {
                let _ = p.args.SetNewWindow(wv);
            }
            let _ = p.args.SetHandled(true);
            let _ = p.deferral.Complete();
        }
    }
}

fn with_controller<R>(slot: u64, f: impl FnOnce(&ICoreWebView2Controller) -> R) -> Option<R> {
    COM_SLOTS.with(|s| s.borrow().controllers.get(&slot).map(f))
}

fn with_webview<R>(slot: u64, f: impl FnOnce(&ICoreWebView2) -> R) -> Option<R> {
    with_controller(slot, |ctrl| unsafe { ctrl.CoreWebView2().ok().map(|wv| f(&wv)) }).flatten()
}

pub fn close_controller(slot: u64) {
    if let Some(ctrl) = COM_SLOTS.with(|s| s.borrow_mut().controllers.remove(&slot)) {
        unsafe {
            let _ = ctrl.Close();
        }
    }
}

pub fn set_controller_visible(slot: u64, visible: bool) {
    with_controller(slot, |ctrl| unsafe {
        let _ = ctrl.SetIsVisible(visible);
    });
}

pub fn set_controller_bounds(slot: u64, x: i32, y: i32, w: i32, h: i32) {
    with_controller(slot, |ctrl| unsafe {
        let _ = ctrl.SetBounds(RECT {
            left: x,
            top: y,
            right: x + w.max(0),
            bottom: y + h.max(0),
        });
    });
}

pub fn notify_parent_moved(slot: u64) {
    with_controller(slot, |ctrl| unsafe {
        let _ = ctrl.NotifyParentWindowPositionChanged();
    });
}

pub fn focus_controller(slot: u64) {
    with_controller(slot, |ctrl| unsafe {
        let _ = ctrl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
    });
}

pub fn tab_navigate(slot: u64, url: &str) {
    let target = HSTRING::from(url);
    with_webview(slot, |wv| unsafe {
        let _ = wv.Navigate(&target);
    });
}

pub fn tab_go_back(slot: u64) {
    with_webview(slot, |wv| unsafe {
        let _ = wv.GoBack();
    });
}

pub fn tab_go_forward(slot: u64) {
    with_webview(slot, |wv| unsafe {
        let _ = wv.GoForward();
    });
}

pub fn tab_reload(slot: u64) {
    with_webview(slot, |wv| unsafe {
        let _ = wv.Reload();
    });
}

pub fn tab_stop(slot: u64) {
    with_webview(slot, |wv| unsafe {
        let _ = wv.Stop();
    });
}

pub fn tab_set_zoom(slot: u64, factor: f64) {
    let clamped = factor.clamp(0.5, 3.0);
    with_controller(slot, |ctrl| unsafe {
        let _ = ctrl.SetZoomFactor(clamped);
    });
}

pub fn tab_set_muted(slot: u64, muted: bool) {
    with_webview(slot, |wv| unsafe {
        if let Ok(wv8) = wv.cast::<ICoreWebView2_8>() {
            let _ = wv8.SetIsMuted(muted);
        }
    });
}

pub fn tab_open_devtools(slot: u64) {
    with_webview(slot, |wv| unsafe {
        let _ = wv.OpenDevToolsWindow();
    });
}

pub fn tab_print(slot: u64) {
    let ok = with_webview(slot, |wv| unsafe {
        if let Ok(wv16) = wv.cast::<ICoreWebView2_16>() {
            wv16.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER)
                .is_ok()
        } else {
            false
        }
    });
    if ok != Some(true) {
        with_webview(slot, |wv| unsafe {
            let _ = wv.ExecuteScript(w!("window.print();"), None);
        });
    }
}

pub fn tab_save_as(slot: u64) {
    with_webview(slot, |wv| unsafe {
        if let Ok(wv25) = wv.cast::<ICoreWebView2_25>() {
            let _ = wv25.ShowSaveAsUI(&ShowSaveAsUICompletedHandler::create(Box::new(|_, _| {
                Ok(())
            })));
        }
    });
}

pub fn tab_resume(slot: u64) {
    with_webview(slot, |wv| unsafe {
        if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
            let _ = wv3.Resume();
        }
    });
}

pub fn tab_try_suspend(
    slot: u64,
    window_id: WindowId,
    tab_id: u64,
    proxy: EventLoopProxy<BrowserEvent>,
) {
    with_webview(slot, |wv| unsafe {
        if let Ok(wv3) = wv.cast::<ICoreWebView2_3>() {
            let _ = wv3.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(
                move |hr, ok| {
                    let suspended = hr.is_ok() && ok;
                    let _ = proxy.send_event(BrowserEvent::TabSuspendResult {
                        window_id,
                        tab_id,
                        suspended,
                    });
                    Ok(())
                },
            )));
        }
    });
}

pub fn tab_post_internal_json(slot: u64, json_str: &str) {
    let msg = HSTRING::from(json_str);
    with_webview(slot, |wv| unsafe {
        let _ = wv.PostWebMessageAsJson(&msg);
    });
}

fn with_finder<R>(slot: u64, f: impl FnOnce(&ICoreWebView2Find) -> R) -> Option<R> {
    with_webview(slot, |wv| unsafe {
        wv.cast::<ICoreWebView2_28>()
            .ok()
            .and_then(|wv28| wv28.Find().ok())
            .map(|finder| f(&finder))
    })
    .flatten()
}

pub fn tab_start_find(slot: u64, term: &str) {
    let trimmed = term.to_string();
    if trimmed.is_empty() {
        tab_stop_find(slot);
        return;
    }
    let env_opt = shared_environment();
    let handled = with_finder(slot, |finder| unsafe {
        if let Some(env) = env_opt.as_ref() {
            if let Ok(env15) = env.cast::<ICoreWebView2Environment15>() {
                if let Ok(opts) = env15.CreateFindOptions() {
                    let hterm = HSTRING::from(trimmed.as_str());
                    let _ = opts.SetFindTerm(&hterm);
                    let _ = opts.SetSuppressDefaultFindDialog(true);
                    let _ = opts.SetShouldHighlightAllMatches(true);
                    let _ = opts.SetIsCaseSensitive(false);
                    let _ = finder.Start(
                        &opts,
                        &FindStartCompletedHandler::create(Box::new(|_| Ok(()))),
                    );
                    return true;
                }
            }
        }
        false
    });
    if handled != Some(true) {
        let escaped = serde_json::to_string(&trimmed).unwrap_or_else(|_| "\"\"".to_string());
        let js = HSTRING::from(format!("window.find({escaped}, false, false, true);"));
        with_webview(slot, |wv| unsafe {
            let _ = wv.ExecuteScript(&js, None);
        });
    }
}

pub fn tab_find_next(slot: u64, term: &str) {
    let handled = with_finder(slot, |finder| unsafe {
        let _ = finder.FindNext();
        true
    });
    if handled != Some(true) && !term.is_empty() {
        let escaped = serde_json::to_string(term).unwrap_or_else(|_| "\"\"".to_string());
        let js = HSTRING::from(format!("window.find({escaped}, false, false, true);"));
        with_webview(slot, |wv| unsafe {
            let _ = wv.ExecuteScript(&js, None);
        });
    }
}

pub fn tab_find_prev(slot: u64, term: &str) {
    let handled = with_finder(slot, |finder| unsafe {
        let _ = finder.FindPrevious();
        true
    });
    if handled != Some(true) && !term.is_empty() {
        let escaped = serde_json::to_string(term).unwrap_or_else(|_| "\"\"".to_string());
        let js = HSTRING::from(format!("window.find({escaped}, false, true, true);"));
        with_webview(slot, |wv| unsafe {
            let _ = wv.ExecuteScript(&js, None);
        });
    }
}

pub fn tab_stop_find(slot: u64) {
    with_finder(slot, |finder| unsafe {
        let _ = finder.Stop();
    });
}

pub fn cancel_web_download(dl_slot: u64) {
    let op_opt = COM_SLOTS.with(|s| s.borrow().download_ops.get(&dl_slot).cloned());
    if let Some(op) = op_opt {
        unsafe {
            let _ = op.Cancel();
        }
    }
}

pub fn pause_web_download(dl_slot: u64) {
    let op_opt = COM_SLOTS.with(|s| s.borrow().download_ops.get(&dl_slot).cloned());
    if let Some(op) = op_opt {
        unsafe {
            let _ = op.Pause();
        }
    }
}

pub fn resume_web_download(dl_slot: u64) {
    let op_opt = COM_SLOTS.with(|s| s.borrow().download_ops.get(&dl_slot).cloned());
    if let Some(op) = op_opt {
        unsafe {
            let _ = op.Resume();
        }
    }
}

pub fn clear_browsing_data_selective(
    slot: u64,
    clear_cookies: bool,
    clear_cache: bool,
    since_unix: Option<f64>,
    window_id: WindowId,
    proxy: EventLoopProxy<BrowserEvent>,
) {
    let mut raw = 0i32;
    if clear_cookies {
        raw |= COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES.0;
    }
    if clear_cache {
        raw |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0
            | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE.0;
    }
    if raw == 0 {
        return;
    }
    let mask = COREWEBVIEW2_BROWSING_DATA_KINDS(raw);
    let label = match (clear_cookies, clear_cache) {
        (true, true) => "cookies_cache",
        (true, false) => "cookies",
        _ => "cache",
    }
    .to_string();

    with_webview(slot, |wv| unsafe {
        if let Ok(wv13) = wv.cast::<ICoreWebView2_13>() {
            if let Ok(profile) = wv13.Profile() {
                if let Ok(p2) = profile.cast::<ICoreWebView2Profile2>() {
                    let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |_| {
                        let _ = proxy.send_event(BrowserEvent::BrowsingDataCleared {
                            window_id,
                            kind: label.clone(),
                        });
                        Ok(())
                    }));
                    if let Some(start) = since_unix {
                        let end = now_unix() as f64;
                        let _ = p2.ClearBrowsingDataInTimeRange(mask, start, end, &handler);
                    } else {
                        let _ = p2.ClearBrowsingData(mask, &handler);
                    }
                }
            }
        }
    });
}

pub fn clear_domain_cookies(
    slot: u64,
    domain: &str,
    window_id: WindowId,
    proxy: EventLoopProxy<BrowserEvent>,
) {
    let d = domain.trim().to_ascii_lowercase();
    if d.is_empty() {
        return;
    }
    let uri = HSTRING::from(format!("https://{d}"));
    with_webview(slot, |wv| unsafe {
        if let Ok(wv2) = wv.cast::<ICoreWebView2_2>() {
            if let Ok(mgr) = wv2.CookieManager() {
                let mgr_cb = mgr.clone();
                let d_cb = d.clone();
                let _ = mgr.GetCookies(
                    &uri,
                    &GetCookiesCompletedHandler::create(Box::new(move |_, list_opt| {
                        let mut removed = 0usize;
                        if let Some(list) = list_opt {
                            let mut cnt = 0u32;
                            let _ = list.Count(&mut cnt);
                            for i in 0..cnt {
                                if let Ok(cookie) = list.GetValueAtIndex(i) {
                                    if mgr_cb.DeleteCookie(&cookie).is_ok() {
                                        removed += 1;
                                    }
                                }
                            }
                        }
                        let _ = mgr_cb.DeleteCookiesWithDomainAndPath(
                            w!(""),
                            &HSTRING::from(d_cb.as_str()),
                            w!("/"),
                        );
                        let _ = proxy.send_event(BrowserEvent::DomainCookiesCleared {
                            window_id,
                            domain: d_cb.clone(),
                            count: removed,
                        });
                        Ok(())
                    })),
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omnibox_resolves_urls_local_and_search_engines() {
        assert_eq!(resolve_omnibox_input("", "google"), NEWTAB_URL);
        assert_eq!(
            resolve_omnibox_input("chromerust://settings", "google"),
            "https://chromerust.internal/settings"
        );
        assert_eq!(
            resolve_omnibox_input("rustyt://bookmarks", "google"),
            "https://chromerust.internal/bookmarks"
        );
        assert_eq!(
            resolve_omnibox_input("github.com/rust-lang", "google"),
            "https://github.com/rust-lang"
        );
        assert_eq!(
            resolve_omnibox_input("localhost:3000", "google"),
            "http://localhost:3000"
        );
        assert_eq!(
            resolve_omnibox_input("rust webview", "google"),
            "https://www.google.com/search?q=rust+webview"
        );
        assert_eq!(
            resolve_omnibox_input("rust webview", "duckduckgo"),
            "https://duckduckgo.com/?q=rust+webview"
        );
        assert_eq!(
            resolve_omnibox_input("rust webview", "bing"),
            "https://www.bing.com/search?q=rust+webview"
        );
    }

    #[test]
    fn internal_origin_check_rejects_spoofed_domains() {
        assert!(is_internal_origin("https://chromerust.internal"));
        assert!(is_internal_origin("https://chromerust.internal/settings"));
        assert!(!is_internal_origin("https://chromerust.internal.evil.com/settings"));
        assert!(!is_internal_origin("http://chromerust.internal/settings"));
        assert!(!is_internal_origin("https://www.google.com/"));
        assert!(!is_internal_origin("about:blank"));
    }

    #[test]
    fn oauth_popup_and_adblock_matching() {
        assert!(is_auth_or_popup_request(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=1",
            false,
            false
        ));
        assert!(is_auth_or_popup_request(
            "https://github.com/login/oauth/authorize",
            false,
            false
        ));
        assert!(is_auth_or_popup_request("https://example.com/popup", true, false));
        assert!(!is_auth_or_popup_request(
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            false,
            false
        ));

        assert!(is_ad_or_tracker_url("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js"));
        assert!(is_ad_or_tracker_url("https://stats.g.doubleclick.net/r/collect"));
        assert!(is_ad_or_tracker_url("https://connect.facebook.net/tr?id=123"));
        assert!(!is_ad_or_tracker_url("https://accounts.google.com/ServiceLogin"));
        assert!(!is_ad_or_tracker_url("https://github.com/rust-lang/rust"));
        assert_eq!(extract_host("https://www.YouTube.com:443/watch?v=abc"), "www.youtube.com");
    }

    #[test]
    fn tab_pin_reorder_and_close_helpers() {
        let mut list = vec![(1u64, true), (2, true), (3, false), (4, false), (5, false)];
        reorder_with_pin_invariant(&mut list, |x| x.1, 4, 0);
        // Unpinned tab 5 cannot jump ahead of pinned tabs 1, 2
        assert_eq!(list.iter().map(|x| x.0).collect::<Vec<_>>(), vec![1, 2, 5, 3, 4]);
        reorder_with_pin_invariant(&mut list, |x| x.1, 0, 4);
        // Pinned tab 1 cannot move past pinned region
        assert_eq!(list.iter().map(|x| x.0).collect::<Vec<_>>(), vec![2, 1, 5, 3, 4]);

        assert_eq!(tab_ids_to_close_others(&list, 5), vec![3, 4]);
        assert_eq!(tab_ids_to_close_right(&list, 5), vec![3, 4]);
        assert_eq!(tab_ids_to_close_right(&list, 2), vec![5, 3, 4]);
    }

    #[test]
    fn closed_tab_stack_and_startup_urls() {
        let mut stack = ClosedTabStack::default();
        stack.push("https://a.example".to_string(), "A".to_string());
        stack.push("https://b.example".to_string(), "B".to_string());
        assert_eq!(stack.pop().unwrap().url, "https://b.example");
        assert_eq!(stack.pop().unwrap().url, "https://a.example");
        assert!(stack.pop().is_none());

        let settings = BrowserSettings::default();
        let saved = vec![
            SessionTab {
                position: 0,
                url: "https://www.youtube.com".to_string(),
                title: "YT".to_string(),
                is_active: false,
                is_pinned: true,
            },
            SessionTab {
                position: 1,
                url: "rustyt://bookmarks".to_string(),
                title: "Bookmarks".to_string(),
                is_active: true,
                is_pinned: false,
            },
        ];

        let (urls, active) = decide_startup_urls(&settings, &saved, false, &[]);
        assert_eq!(urls.len(), 2);
        assert_eq!(active, 1);
        assert!(urls[0].1);
        assert_eq!(urls[1].0, "https://chromerust.internal/bookmarks");

        let (inc_urls, inc_active) = decide_startup_urls(&settings, &saved, true, &[]);
        assert_eq!(inc_urls, vec![(NEWTAB_URL.to_string(), false)]);
        assert_eq!(inc_active, 0);

        let (cli_urls, _) =
            decide_startup_urls(&settings, &saved, false, &["accounts.google.com".to_string()]);
        assert_eq!(cli_urls, vec![("https://accounts.google.com".to_string(), false)]);
    }

    #[test]
    fn move_tab_reorders_clamps_preserves_pins_active_and_session() {
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct MockTab {
            id: u64,
            pinned: bool,
            url: &'static str,
        }

        let mut tabs = vec![
            MockTab { id: 1, pinned: true, url: "https://pin-a.example" },
            MockTab { id: 2, pinned: true, url: "https://pin-b.example" },
            MockTab { id: 3, pinned: false, url: "https://u-c.example" },
            MockTab { id: 4, pinned: false, url: "https://u-d.example" },
            MockTab { id: 5, pinned: false, url: "https://u-e.example" },
        ];
        let active_tab_id = 4u64;

        // Same index -> no-op
        assert!(!move_tab(&mut tabs, |t| t.id, |t| t.pinned, 3, 2));
        // Missing ID -> no-op
        assert!(!move_tab(&mut tabs, |t| t.id, |t| t.pinned, 999, 2));

        // Left -> right inside unpinned region
        assert!(move_tab(&mut tabs, |t| t.id, |t| t.pinned, 3, 4));
        assert_eq!(tabs.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 2, 4, 5, 3]);

        // Right -> left inside unpinned region
        assert!(move_tab(&mut tabs, |t| t.id, |t| t.pinned, 3, 2));
        assert_eq!(tabs.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5]);

        // Out-of-bounds to_index clamps to end of unpinned region
        assert!(move_tab(&mut tabs, |t| t.id, |t| t.pinned, 4, 999));
        assert_eq!(tabs.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 2, 3, 5, 4]);

        // Unpinned tab cannot cross ahead of pinned tabs (clamps to pinned_count = 2)
        assert!(move_tab(&mut tabs, |t| t.id, |t| t.pinned, 5, 0));
        assert_eq!(tabs.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1, 2, 5, 3, 4]);
        // Already at pinned boundary -> moving to 0 again is no-op
        assert!(!move_tab(&mut tabs, |t| t.id, |t| t.pinned, 5, 0));

        // Pinned tab cannot cross into unpinned tabs (clamps to pinned_count - 1 = 1)
        assert!(move_tab(&mut tabs, |t| t.id, |t| t.pinned, 1, 99));
        assert_eq!(tabs.iter().map(|t| t.id).collect::<Vec<_>>(), vec![2, 1, 5, 3, 4]);

        // active_tab_id remains intact and present after moves
        assert_eq!(active_tab_id, 4u64);
        assert!(tabs.iter().any(|t| t.id == active_tab_id));

        // Session persistence round-trip matches reordered tab sequence
        let db = crate::db::BrowserDb::open_in_memory().unwrap();
        let rows: Vec<(String, String, bool, bool)> = tabs
            .iter()
            .map(|t| (t.url.to_string(), format!("Tab {}", t.id), t.id == active_tab_id, t.pinned))
            .collect();
        db.save_session(&rows).unwrap();
        let loaded = db.load_session().unwrap();
        let (startup_urls, active_idx) =
            decide_startup_urls(&BrowserSettings::default(), &loaded, false, &[]);
        assert_eq!(
            startup_urls.iter().map(|(u, _)| u.as_str()).collect::<Vec<_>>(),
            vec![
                "https://pin-b.example",
                "https://pin-a.example",
                "https://u-e.example",
                "https://u-c.example",
                "https://u-d.example",
            ]
        );
        assert_eq!(
            startup_urls.iter().map(|(_, p)| *p).collect::<Vec<_>>(),
            vec![true, true, false, false, false]
        );
        assert_eq!(active_idx, 4);
    }

    #[test]
    fn internal_origin_blocks_spoofed_hosts_and_range_parser_works() {
        assert!(is_internal_origin("https://chromerust.internal"));
        assert!(is_internal_origin("https://chromerust.internal/downloads"));
        assert!(!is_internal_origin("https://chromerust.internal.evil.com/downloads"));
        assert!(!is_internal_origin("http://chromerust.internal/downloads"));
        assert!(!is_internal_origin("https://example.com"));

        assert_eq!(parse_http_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_http_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_http_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_http_range("bytes=2000-2001", 1000), None);
    }
}
