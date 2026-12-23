//! Smart Background RAM Monitor (Read-Only + Manual Soft-Close).
//!
//! Verdict on this machine's dry-run audit: `CHỈ GIỮ XEM + THAO TÁC TAY`.
//! No automatic background killing or `EmptyWorkingSet` trimming is performed.
//! Clicking the `RAM XX%` chip opens a frosted-glass popover listing Top 5 process groups,
//! tagged `Bảo vệ` / `Đang dùng` / `Nền thừa`, with a manual soft-close (`WM_CLOSE`) button
//! exclusively for non-protected apps.

use std::collections::{HashMap, HashSet};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, SetThreadPriority,
    THREAD_PRIORITY_BELOW_NORMAL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RamCategory {
    Protected,
    Active,
    Reclaimable,
}

impl RamCategory {
    pub fn label(self) -> &'static str {
        match self {
            RamCategory::Protected => "Bảo vệ",
            RamCategory::Active => "Đang dùng",
            RamCategory::Reclaimable => "Nền thừa",
        }
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // `name` and `private_mb` are retained for diagnostics / sorting / unit tests
pub struct ProcGroup {
    pub name: String,
    pub display_name: String,
    pub pids: Vec<u32>,
    pub count: usize,
    pub working_set_mb: f64,
    pub private_mb: f64,
    pub category: RamCategory,
    pub reason: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct RamSnapshot {
    pub total_mb: u64,
    pub used_mb: u64,
    pub load_pct: u32,
    pub groups: Vec<ProcGroup>,
}

const PROTECTED_EXACT: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "memory compression",
    "secure system",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "svchost.exe",
    "dwm.exe",
    "winlogon.exe",
    "fontdrvhost.exe",
    "sihost.exe",
    "explorer.exe",
    "ctfmon.exe",
    "textinputhost.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "searchindexer.exe",
    "runtimebroker.exe",
    "dllhost.exe",
    "conhost.exe",
    "taskhostw.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "wudfhost.exe",
    "msmpeng.exe",
    "mpdefendercoreservice.exe",
    "nissrv.exe",
    "securityhealthservice.exe",
    "securityhealthsystray.exe",
    "nvidia overlay.exe",
    "zalo.exe",
    "code.exe",
    "cursor.exe",
    "cargo.exe",
    "rustc.exe",
    "git.exe",
    "rust-analyzer.exe",
    "topbar.exe",
    "reshell.exe",
    "rs-launcher.exe",
    "rs.exe",
    "rust-explorer.exe",
    "rtaskmgr-win32.exe",
    "chrome-rust.exe",
    "rust-yt-browser.exe",
    "ffmpeg.exe",
];

const PROTECTED_PREFIXES: &[&str] = &[
    "unikey",
    "evkey",
    "openkey",
    "killer",
    "igfx",
    "amd",
    "radeon",
    "nvdisplay",
    "nvcontainer",
    "nvidia",
    "rtkaud",
    "realtek",
    "language_server",
    "ollama",
];

const ACTIVE_USER_APPS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "claude.exe",
    "msedgewebview2.exe",
    "discord.exe",
    "telegram.exe",
];

pub fn is_protected_exe(exe_name: &str) -> bool {
    let low = exe_name.trim().to_ascii_lowercase();
    PROTECTED_EXACT.contains(&low.as_str()) || PROTECTED_PREFIXES.iter().any(|p| low.starts_with(p))
}

pub fn classify_group(exe_name: &str, has_foreground: bool, has_visible_window: bool) -> (RamCategory, &'static str) {
    let low = exe_name.trim().to_ascii_lowercase();
    if is_protected_exe(&low) {
        return (RamCategory::Protected, "Danh sách bảo vệ");
    }
    if has_foreground {
        return (RamCategory::Protected, "Cửa sổ đang dùng");
    }
    if has_visible_window || ACTIVE_USER_APPS.contains(&low.as_str()) {
        return (RamCategory::Active, "Ứng dụng đang mở");
    }
    (RamCategory::Reclaimable, "Tiến trình nền")
}

fn friendly_name(exe_name: &str) -> String {
    let low = exe_name.to_ascii_lowercase();
    match low.as_str() {
        "chrome.exe" => "Google Chrome".to_string(),
        "msedge.exe" => "Microsoft Edge".to_string(),
        "msedgewebview2.exe" => "WebView2".to_string(),
        "claude.exe" => "Claude".to_string(),
        "memory compression" => "Memory Compression".to_string(),
        "svchost.exe" => "Windows Services".to_string(),
        "msmpeng.exe" => "Windows Defender".to_string(),
        "explorer.exe" => "Windows Explorer".to_string(),
        "onedrive.exe" => "OneDrive".to_string(),
        _ => exe_name.strip_suffix(".exe").or_else(|| exe_name.strip_suffix(".EXE")).unwrap_or(exe_name).to_string(),
    }
}

pub struct RawProcEntry {
    pub pid: u32,
    pub name: String,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
}

/// Pure grouping & sorting helper (used by both live sampler and unit tests).
pub fn group_entries(
    entries: &[RawProcEntry],
    fg_pids: &HashSet<u32>,
    visible_pids: &HashSet<u32>,
) -> Vec<ProcGroup> {
    let mut map: HashMap<String, (String, Vec<u32>, u64, u64, bool, bool)> = HashMap::new();
    for e in entries {
        let key = e.name.to_ascii_lowercase();
        let entry = map.entry(key).or_insert_with(|| (e.name.clone(), Vec::new(), 0, 0, false, false));
        entry.1.push(e.pid);
        entry.2 = entry.2.saturating_add(e.working_set_bytes);
        entry.3 = entry.3.saturating_add(e.private_bytes);
        if fg_pids.contains(&e.pid) {
            entry.4 = true;
        }
        if visible_pids.contains(&e.pid) {
            entry.5 = true;
        }
    }
    let mut groups: Vec<ProcGroup> = map
        .into_values()
        .map(|(name, pids, ws, priv_b, has_fg, has_vis)| {
            let (category, reason) = classify_group(&name, has_fg, has_vis);
            let count = pids.len();
            ProcGroup {
                display_name: friendly_name(&name),
                name,
                pids,
                count,
                working_set_mb: ws as f64 / (1024.0 * 1024.0),
                private_mb: priv_b as f64 / (1024.0 * 1024.0),
                category,
                reason,
            }
        })
        .collect();
    groups.sort_by(|a, b| b.working_set_mb.total_cmp(&a.working_set_mb));
    groups
}

/// Manual soft-close (`WM_CLOSE` ONLY). Hard-refuses any `Protected` group.
pub fn soft_close_group(group: &ProcGroup) -> usize {
    if group.category == RamCategory::Protected {
        return 0;
    }
    struct CloseCtx<'a> {
        pids: &'a [u32],
        sent: usize,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> i32 {
        let ctx = unsafe { &mut *(lp as *mut CloseCtx<'_>) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if ctx.pids.contains(&pid) && unsafe { IsWindowVisible(hwnd) } != 0 {
            if unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) } != 0 {
                ctx.sent += 1;
            }
        }
        1
    }
    let mut ctx = CloseCtx { pids: &group.pids, sent: 0 };
    unsafe { EnumWindows(Some(cb), &mut ctx as *mut _ as LPARAM) };
    ctx.sent
}

#[repr(C)]
#[allow(non_snake_case)]
struct ProcessMemoryCountersEx {
    cb: u32,
    PageFaultCount: u32,
    PeakWorkingSetSize: usize,
    WorkingSetSize: usize,
    QuotaPeakPagedPoolUsage: usize,
    QuotaPagedPoolUsage: usize,
    QuotaPeakNonPagedPoolUsage: usize,
    QuotaNonPagedPoolUsage: usize,
    PagefileUsage: usize,
    PeakPagefileUsage: usize,
    PrivateUsage: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn K32GetProcessMemoryInfo(process: HANDLE, counters: *mut ProcessMemoryCountersEx, cb: u32) -> i32;
}

unsafe fn visible_and_fg_pids() -> (HashSet<u32>, HashSet<u32>) {
    let mut fg_set = HashSet::new();
    let fg = GetForegroundWindow();
    if !fg.is_null() {
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        if pid != 0 {
            fg_set.insert(pid);
        }
    }
    let mut vis = HashSet::new();
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> i32 {
        if unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid != 0 {
                unsafe { (*(lp as *mut HashSet<u32>)).insert(pid) };
            }
        }
        1
    }
    EnumWindows(Some(each), &mut vis as *mut _ as LPARAM);
    (fg_set, vis)
}

pub fn sample_now() -> RamSnapshot {
    unsafe {
        let mut mem: MEMORYSTATUSEX = zeroed();
        mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut mem);
        let total_mb = mem.ullTotalPhys / (1024 * 1024);
        let avail_mb = mem.ullAvailPhys / (1024 * 1024);
        let used_mb = total_mb.saturating_sub(avail_mb);

        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return RamSnapshot { total_mb, used_mb, load_pct: mem.dwMemoryLoad, groups: Vec::new() };
        }
        let mut entries = Vec::with_capacity(128);
        let mut pe: PROCESSENTRY32W = zeroed();
        pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let my_pid = GetCurrentProcessId();
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                let len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(pe.szExeFile.len());
                let name = String::from_utf16_lossy(&pe.szExeFile[..len]);
                let (mut ws, mut priv_b) = (0u64, 0u64);
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pe.th32ProcessID);
                if !h.is_null() {
                    let mut pmc: ProcessMemoryCountersEx = zeroed();
                    pmc.cb = size_of::<ProcessMemoryCountersEx>() as u32;
                    if K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) != 0 {
                        ws = pmc.WorkingSetSize as u64;
                        priv_b = pmc.PrivateUsage as u64;
                    }
                    CloseHandle(h);
                }
                if pe.th32ProcessID != 0 && pe.th32ProcessID != my_pid && ws > 0 {
                    entries.push(RawProcEntry { pid: pe.th32ProcessID, name, working_set_bytes: ws, private_bytes: priv_b });
                } else if pe.th32ProcessID == my_pid && ws > 0 {
                    entries.push(RawProcEntry { pid: my_pid, name: "topbar.exe".to_string(), working_set_bytes: ws, private_bytes: priv_b });
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        let (fg, vis) = visible_and_fg_pids();
        let groups = group_entries(&entries, &fg, &vis);
        RamSnapshot { total_mb, used_mb, load_pct: mem.dwMemoryLoad, groups }
    }
}

static SNAPSHOT: OnceLock<Mutex<RamSnapshot>> = OnceLock::new();
static WORKER_STARTED: AtomicBool = AtomicBool::new(false);
static POP_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static POP_ROWS: OnceLock<Mutex<Vec<(RECT, ProcGroup)>>> = OnceLock::new();

pub fn start_worker() {
    if WORKER_STARTED.compare_exchange(false, true, Relaxed, Relaxed).is_err() {
        return;
    }
    let slot = SNAPSHOT.get_or_init(|| Mutex::new(RamSnapshot::default()));
    std::thread::spawn(move || unsafe {
        SetThreadPriority(windows_sys::Win32::System::Threading::GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        loop {
            let s = sample_now();
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = s;
            let hw = POP_HWND.load(Relaxed) as HWND;
            if !hw.is_null() && IsWindowVisible(hw) != 0 {
                InvalidateRect(hw, null(), 0);
            }
            std::thread::sleep(std::time::Duration::from_millis(2000));
        }
    });
}

pub fn latest() -> RamSnapshot {
    start_worker();
    SNAPSHOT.get_or_init(|| Mutex::new(RamSnapshot::default())).lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn refresh_async() {
    let slot = SNAPSHOT.get_or_init(|| Mutex::new(RamSnapshot::default()));
    std::thread::spawn(move || {
        let s = sample_now();
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = s;
        let hw = POP_HWND.load(Relaxed) as HWND;
        if !hw.is_null() && unsafe { IsWindowVisible(hw) } != 0 {
            unsafe { InvalidateRect(hw, null(), 0) };
        }
    });
}

/// Toggles the lightweight frosted-glass RAM popover anchored near screen coordinate `(anchor_x, anchor_y)`.
pub unsafe fn toggle_popover(anchor_x: i32, anchor_y: i32) {
    let cur = POP_HWND.load(Relaxed) as HWND;
    if !cur.is_null() && IsWindow(cur) != 0 && IsWindowVisible(cur) != 0 {
        ShowWindow(cur, SW_HIDE);
        return;
    }
    refresh_async();
    let w = crate::sc(360);
    let h = crate::sc(256);
    let hw = if !cur.is_null() && IsWindow(cur) != 0 {
        cur
    } else {
        let class = crate::wide("winrust-ram-popover");
        let inst = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(popover_proc);
        wc.hInstance = inst;
        wc.lpszClassName = class.as_ptr();
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.as_ptr(),
            crate::wide("RAM").as_ptr(),
            WS_POPUP,
            0,
            0,
            w,
            h,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        crate::liquid::adopt(hwnd);
        POP_HWND.store(hwnd as isize, Relaxed);
        hwnd
    };
    let ml = crate::barmon::left();
    let mr = ml + crate::barmon::width();
    let mt = crate::barmon::top();
    let x = (anchor_x - w / 2).clamp(ml + crate::sc(8), (mr - w - crate::sc(8)).max(ml + crate::sc(8)));
    let y = (anchor_y - h - crate::sc(10)).max(mt + crate::sc(8));
    SetWindowPos(hw, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
    SetForegroundWindow(hw);
    InvalidateRect(hw, null(), 0);
}

unsafe fn paint_popover(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let wdc = BeginPaint(hwnd, &mut ps);
    let mut r: RECT = zeroed();
    GetClientRect(hwnd, &mut r);
    let (w, h) = (r.right, r.bottom);
    if w <= 0 || h <= 0 {
        EndPaint(hwnd, &ps);
        return;
    }
    let dc = CreateCompatibleDC(wdc);
    let (bmp, bits) = crate::mac::dib(wdc, w, h);
    if dc.is_null() || bmp.is_null() || bits.is_null() {
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        EndPaint(hwnd, &ps);
        return;
    }
    let old_bmp = SelectObject(dc, bmp);
    let _frame = crate::liquid::frame(dc, bits, w, h);
    crate::liquid::base(hwnd, bits, w, h, crate::sc(14), crate::liquid::Mat::Panel, false);
    let _pm = winrust_common::dwrite::premultiplied_scope(true);
    SetBkMode(dc, TRANSPARENT as i32);

    let light = winrust_common::style::mac_light();
    let fg = if light { 0x001E_1C1C } else { 0x00ED_ECEC };
    let dim = if light { 0x006A_6662 } else { 0x0090_8B8B };
    let accent = if light { 0x0052_8030 } else { 0x006C_A430 };
    let warn = 0x0040_9CE0; // muted amber in BGR
    let f_ui = CreateFontW(-crate::sc(13).max(1), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, crate::wide("Segoe UI Variable").as_ptr());
    let f_sub = CreateFontW(-crate::sc(11).max(1), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, crate::wide("Segoe UI Variable").as_ptr());
    let f_mono = CreateFontW(-crate::sc(12).max(1), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, crate::wide("Consolas").as_ptr());
    let old_f = SelectObject(dc, f_ui);

    let snap = latest();
    let pad = crate::sc(14);
    crate::text(dc, "Bộ nhớ RAM", RECT { left: pad, top: crate::sc(10), right: w / 2, bottom: crate::sc(34) }, fg, DT_LEFT);
    SelectObject(dc, f_mono);
    let summary = format!("{:.1} / {:.1} GB ({}%)", snap.used_mb as f64 / 1024.0, snap.total_mb as f64 / 1024.0, snap.load_pct);
    crate::text(dc, &summary, RECT { left: w / 2 - crate::sc(24), top: crate::sc(10), right: w - pad, bottom: crate::sc(34) }, fg, DT_RIGHT);

    let mut rows_out = Vec::new();
    let row_h = crate::sc(36);
    let mut y = crate::sc(44);
    for g in snap.groups.iter().take(5) {
        let name = if g.count > 1 { format!("{} ({})", g.display_name, g.count) } else { g.display_name.clone() };
        SelectObject(dc, f_ui);
        crate::text(dc, &name, RECT { left: pad, top: y, right: w - crate::sc(175), bottom: y + crate::sc(20) }, fg, DT_LEFT);
        SelectObject(dc, f_sub);
        let tag_col = match g.category {
            RamCategory::Protected => accent,
            RamCategory::Active => dim,
            RamCategory::Reclaimable => warn,
        };
        crate::text(dc, &format!("{} · {}", g.category.label(), g.reason), RECT { left: pad, top: y + crate::sc(18), right: w - crate::sc(175), bottom: y + row_h }, tag_col, DT_LEFT);
        SelectObject(dc, f_mono);
        crate::text(
            dc,
            &format!("{:.0} MB", g.working_set_mb),
            RECT { left: w - crate::sc(168), top: y, right: w - crate::sc(78), bottom: y + row_h },
            fg,
            DT_RIGHT,
        );
        if g.category != RamCategory::Protected {
            let btn = RECT { left: w - pad - crate::sc(56), top: y + crate::sc(6), right: w - pad, bottom: y + row_h - crate::sc(6) };
            crate::liquid::fill(dc, btn.left as f32, btn.top as f32, (btn.right - btn.left) as f32, (btn.bottom - btn.top) as f32, crate::sc(5) as f32, if light { 0x00DCDCE0 } else { 0x0030_2C2C }, 0.92);
            SelectObject(dc, f_sub);
            crate::text(dc, "Đóng", btn, fg, DT_CENTER);
            rows_out.push((btn, g.clone()));
        }
        y += row_h + crate::sc(3);
    }
    *POP_ROWS.get_or_init(|| Mutex::new(Vec::new())).lock().unwrap_or_else(|e| e.into_inner()) = rows_out;

    SelectObject(dc, old_f);
    DeleteObject(f_ui);
    DeleteObject(f_sub);
    DeleteObject(f_mono);
    drop(_pm);
    drop(_frame);
    crate::liquid::present(hwnd, dc, bits, w, h);
    SelectObject(dc, old_bmp);
    DeleteObject(bmp);
    DeleteDC(dc);
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn popover_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint_popover(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_KEYDOWN if wp == VK_ESCAPE as usize => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_ACTIVATE if (wp & 0xFFFF) == WA_INACTIVE as usize => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let target = POP_ROWS
                .get()
                .map(|m| {
                    m.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .iter()
                        .find(|(rc, _)| x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom)
                        .map(|(_, g)| g.clone())
                })
                .flatten();
            if let Some(group) = target {
                let _ = soft_close_group(&group);
                refresh_async();
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_DESTROY => {
            crate::liquid::forget(hwnd);
            POP_HWND.store(0, Relaxed);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_allowlist_covers_critical_and_active_apps() {
        for exe in [
            "Memory Compression",
            "svchost.exe",
            "MsMpEng.exe",
            "ctfmon.exe",
            "UniKeyNT.exe",
            "EVKey64.exe",
            "KillerNetworkService.exe",
            "igfxEM.exe",
            "Zalo.exe",
            "NVIDIA Overlay.exe",
            "Code.exe",
            "topbar.exe",
            "rust-explorer.exe",
        ] {
            let (cat, _) = classify_group(exe, false, false);
            assert_eq!(cat, RamCategory::Protected, "{exe} must be Protected");
        }
        assert_eq!(classify_group("chrome.exe", true, true).0, RamCategory::Protected);
        assert_eq!(classify_group("claude.exe", false, true).0, RamCategory::Active);
        assert_eq!(classify_group("OneDrive.exe", false, false).0, RamCategory::Reclaimable);
    }

    #[test]
    fn grouping_sums_subprocesses_and_sorts_top_n() {
        let entries = vec![
            RawProcEntry { pid: 1, name: "chrome.exe".into(), working_set_bytes: 200 * 1024 * 1024, private_bytes: 180 * 1024 * 1024 },
            RawProcEntry { pid: 2, name: "chrome.exe".into(), working_set_bytes: 300 * 1024 * 1024, private_bytes: 260 * 1024 * 1024 },
            RawProcEntry { pid: 3, name: "claude.exe".into(), working_set_bytes: 400 * 1024 * 1024, private_bytes: 350 * 1024 * 1024 },
            RawProcEntry { pid: 4, name: "OneDrive.exe".into(), working_set_bytes: 50 * 1024 * 1024, private_bytes: 48 * 1024 * 1024 },
        ];
        let fg = HashSet::from([1u32]);
        let vis = HashSet::from([1u32, 3u32]);
        let groups = group_entries(&entries, &fg, &vis);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].display_name, "Google Chrome");
        assert_eq!(groups[0].count, 2);
        assert!((groups[0].working_set_mb - 500.0).abs() < 0.1);
        assert_eq!(groups[0].category, RamCategory::Protected);
        assert_eq!(groups[1].display_name, "Claude");
        assert_eq!(groups[1].category, RamCategory::Active);
        assert_eq!(groups[2].display_name, "OneDrive");
        assert_eq!(groups[2].category, RamCategory::Reclaimable);
    }

    #[test]
    fn soft_close_refuses_protected_groups() {
        let g = ProcGroup {
            name: "svchost.exe".into(),
            display_name: "Windows Services".into(),
            pids: vec![999999],
            count: 1,
            working_set_mb: 100.0,
            private_mb: 90.0,
            category: RamCategory::Protected,
            reason: "Danh sách bảo vệ",
        };
        assert_eq!(soft_close_group(&g), 0);
    }
}
