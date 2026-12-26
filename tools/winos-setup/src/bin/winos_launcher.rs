#![windows_subsystem = "windows"]
//! WinOS Rust Control Center v1.0.0 (`asInvoker`): sleek dark PerMonitorV2 launcher,
//! instant macOS Dock toggles (magnification, dark/light glass), and 1-click Explorer rescue.
use std::{
    env, fs, mem,
    path::PathBuf,
    process::Command,
    ptr,
    sync::atomic::{AtomicIsize, Ordering},
};
use windows_sys::Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        Gdi::{
            CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreatePen, CreateSolidBrush,
            DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteObject,
            DrawTextW, FF_DONTCARE, FW_NORMAL, FW_SEMIBOLD, FillRect, HBRUSH, HDC, HFONT,
            OUT_DEFAULT_PRECIS, PS_SOLID, RoundRect, SelectObject, SetBkColor, SetBkMode,
            SetTextColor, TRANSPARENT,
        },
    },
    System::{LibraryLoader::GetModuleHandleW, Registry::HKEY_CURRENT_USER},
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED},
        HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetProcessDpiAwarenessContext,
        },
        WindowsAndMessaging::{
            BS_OWNERDRAW, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetDlgCtrlID,
            GetMessageW, GetWindowTextW, HMENU, IDC_ARROW, IDYES, LoadCursorW, MB_ICONINFORMATION,
            MB_ICONWARNING, MB_YESNO, MessageBoxW, PostQuitMessage, RegisterClassW, SWP_NOMOVE,
            SWP_NOZORDER, SW_SHOWNORMAL, SendMessageW, SetWindowPos, SetWindowTextW, ShowWindow,
            TranslateMessage, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_SETFONT,
            WNDCLASSW, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_SYSMENU, WS_VISIBLE,
        },
    },
};
use winos_setup::{
    HKCU_WINOS, current_winlogon_shell, reg_delete_hkcu_value, reg_set_dword,
    restore_default_explorer_with_backup, set_opt_in_shell_with_backup, wide_str,
};

const ID_TITLE: isize = 50;
const ID_STATUS: isize = 51;
const ID_SEC_APPS: isize = 52;
const ID_SEC_MAC: isize = 53;

const ID_EXPLORER: isize = 101;
const ID_TASKMGR: isize = 102;
const ID_SHORTCUTS: isize = 103;
const ID_TOPBAR: isize = 104;
const ID_CHROME_RUST: isize = 105;
const ID_TOGGLE_MAG: isize = 110;
const ID_TOGGLE_GLASS: isize = 111;
const ID_CONFIG: isize = 120;
const ID_RESTORE: isize = 201;
const ID_OPT_IN: isize = 202;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}
const BG_COLOR: COLORREF = rgb(22, 22, 26);
const TEXT_PRIMARY: COLORREF = rgb(238, 238, 244);
const TEXT_MUTED: COLORREF = rgb(160, 165, 178);

static STATUS_HWND: AtomicIsize = AtomicIsize::new(0);
static MAG_BTN_HWND: AtomicIsize = AtomicIsize::new(0);
static GLASS_BTN_HWND: AtomicIsize = AtomicIsize::new(0);
static BG_BRUSH: AtomicIsize = AtomicIsize::new(0);
static FONT_TITLE: AtomicIsize = AtomicIsize::new(0);
static FONT_NORMAL: AtomicIsize = AtomicIsize::new(0);
static FONT_BTN: AtomicIsize = AtomicIsize::new(0);
static FONT_SMALL: AtomicIsize = AtomicIsize::new(0);
static CURRENT_DPI: AtomicIsize = AtomicIsize::new(96);

fn sc(val: i32) -> i32 {
    (val * CURRENT_DPI.load(Ordering::Relaxed) as i32 + 48) / 96
}

fn exe_dir() -> PathBuf {
    env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

fn msgbox(hwnd: HWND, title: &str, body: &str, flags: u32) -> i32 {
    unsafe { MessageBoxW(hwnd, wide_str(body).as_ptr(), wide_str(title).as_ptr(), flags) }
}

fn dock_json_path() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("WinOSRust").join("dock.json"))
}

fn read_mag_enabled() -> bool {
    dock_json_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|s| !s.contains("\"magnification_enabled\": false") && !s.contains("\"magnification_enabled\":false"))
        .unwrap_or(true)
}

fn toggle_mag() -> bool {
    let next = !read_mag_enabled();
    if let Some(p) = dock_json_path() {
        if let Some(dir) = p.parent() { let _ = fs::create_dir_all(dir); }
        let cur = fs::read_to_string(&p).unwrap_or_else(|_| {
            "{\n  \"magnification_enabled\": true,\n  \"base_icon_size\": 42.0,\n  \"max_scale\": 1.45,\n  \"effect_radius\": 2.30,\n  \"spacing\": 8.0,\n  \"reduced_motion\": false\n}\n".into()
        });
        let updated = if cur.contains("magnification_enabled") {
            cur.lines()
                .map(|l| if l.contains("magnification_enabled") { format!("  \"magnification_enabled\": {next},") } else { l.to_string() })
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            cur
        };
        let _ = fs::write(&p, updated);
    }
    winrust_common::style::broadcast();
    next
}

fn toggle_glass_appearance() -> bool {
    let mut cfg = winrust_common::style::glass_cfg();
    let next_light = cfg.appearance != 0;
    cfg.appearance = if next_light { 0 } else { 1 };
    cfg.liquid = true;
    let _ = winrust_common::style::save_glass(&cfg);
    winrust_common::style::broadcast();
    next_light
}

fn shell_status_text() -> String {
    match current_winlogon_shell() {
        Some(val) if !val.trim().is_empty() => format!("Shell (HKCU): {val}"),
        _ => "Shell hiện tại: Windows Explorer mặc định".to_string(),
    }
}

fn update_labels() {
    unsafe {
        let st = STATUS_HWND.load(Ordering::Relaxed) as HWND;
        if !st.is_null() { SetWindowTextW(st, wide_str(&shell_status_text()).as_ptr()); }
        let mb = MAG_BTN_HWND.load(Ordering::Relaxed) as HWND;
        if !mb.is_null() {
            let txt = if read_mag_enabled() { "Phóng to Dock: BẬT" } else { "Phóng to Dock: TẮT" };
            SetWindowTextW(mb, wide_str(txt).as_ptr());
        }
        let gb = GLASS_BTN_HWND.load(Ordering::Relaxed) as HWND;
        if !gb.is_null() {
            let light = winrust_common::style::glass_cfg().appearance == 0;
            let txt = if light { "Kính macOS: SÁNG" } else { "Kính macOS: TỐI" };
            SetWindowTextW(gb, wide_str(txt).as_ptr());
        }
    }
}

fn launch_rel(hwnd: HWND, rel_path: &str, label: &str) {
    let path = exe_dir().join(rel_path);
    if !path.is_file() {
        msgbox(hwnd, "WinOS Rust", &format!("Không tìm thấy {label} tại:\n{}", path.display()), MB_ICONWARNING);
        return;
    }
    let cwd = path.parent().unwrap_or_else(|| path.as_path());
    if let Err(e) = Command::new(&path).current_dir(cwd).spawn() {
        msgbox(hwnd, "WinOS Rust", &format!("Không mở được {label}: {e}"), MB_ICONWARNING);
    }
}

fn open_config(hwnd: HWND) {
    match winrust_common::config::ensure_user_config() {
        Some(p) => { let _ = Command::new("notepad.exe").arg(&p).spawn(); }
        None => { msgbox(hwnd, "WinOS Rust", "Không xác định được %APPDATA%\\WinOSRust\\config.toml.", MB_ICONWARNING); }
    }
}

fn button_palette(id: isize, pressed: bool, focused: bool) -> (COLORREF, COLORREF, COLORREF) {
    let (bg, border, text) = match id {
        ID_TOGGLE_MAG | ID_TOGGLE_GLASS => {
            if pressed { (rgb(48, 74, 122), rgb(110, 160, 245), rgb(245, 250, 255)) }
            else { (rgb(34, 48, 78), rgb(78, 126, 214), rgb(232, 242, 255)) }
        }
        ID_RESTORE => {
            if pressed { (rgb(104, 44, 52), rgb(214, 98, 108), rgb(255, 236, 238)) }
            else { (rgb(74, 32, 38), rgb(176, 78, 86), rgb(255, 226, 228)) }
        }
        ID_CONFIG | ID_OPT_IN => {
            if pressed { (rgb(50, 52, 62), rgb(104, 110, 128), rgb(240, 242, 248)) }
            else { (rgb(32, 33, 40), rgb(64, 67, 78), rgb(214, 218, 226)) }
        }
        _ => {
            if pressed { (rgb(58, 60, 72), rgb(110, 116, 134), rgb(248, 248, 252)) }
            else { (rgb(38, 39, 46), rgb(60, 62, 72), TEXT_PRIMARY) }
        }
    };
    (bg, if focused && !pressed { rgb(112, 146, 210) } else { border }, text)
}

unsafe fn draw_owner_button(dis: &DRAWITEMSTRUCT) {
    let hdc: HDC = dis.hDC;
    let mut rc: RECT = dis.rcItem;
    let pressed = (dis.itemState & ODS_SELECTED) != 0;
    let focused = (dis.itemState & ODS_FOCUS) != 0;
    unsafe {
        let bg_brush = BG_BRUSH.load(Ordering::Relaxed) as HBRUSH;
        if !bg_brush.is_null() { FillRect(hdc, &rc, bg_brush); }
        let (fill_col, border_col, text_col) = button_palette(dis.CtlID as isize, pressed, focused);
        let fill = CreateSolidBrush(fill_col);
        let pen = CreatePen(PS_SOLID, 1, border_col);
        let ob = SelectObject(hdc, fill as _);
        let op = SelectObject(hdc, pen as _);
        let rad = sc(8);
        RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, rad, rad);
        SelectObject(hdc, ob);
        SelectObject(hdc, op);
        DeleteObject(fill as _);
        DeleteObject(pen as _);

        let mut buf = [0u16; 128];
        let len = GetWindowTextW(dis.hwndItem, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 {
            let font = FONT_BTN.load(Ordering::Relaxed) as HFONT;
            let of = if !font.is_null() { SelectObject(hdc, font as _) } else { ptr::null_mut() };
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, text_col);
            if pressed { rc.top += sc(1); rc.bottom += sc(1); }
            DrawTextW(hdc, buf.as_ptr(), len, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            if !of.is_null() { SelectObject(hdc, of); }
        }
    }
}

unsafe fn make_font(pt: i32, weight: i32, dpi: u32) -> HFONT {
    unsafe {
        CreateFontW(
            -((pt * dpi as i32 + 36) / 72), 0, 0, 0, weight, 0, 0, 0,
            DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32,
            wide_str("Segoe UI").as_ptr(),
        )
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC => {
            let hdc = wp as HDC;
            let cid = unsafe { GetDlgCtrlID(lp as HWND) as isize };
            unsafe {
                SetBkMode(hdc, TRANSPARENT as i32);
                SetBkColor(hdc, BG_COLOR);
                SetTextColor(hdc, if cid == ID_STATUS || cid == ID_SEC_APPS || cid == ID_SEC_MAC { TEXT_MUTED } else { TEXT_PRIMARY });
            }
            BG_BRUSH.load(Ordering::Relaxed)
        }
        WM_DRAWITEM => {
            let dis = lp as *const DRAWITEMSTRUCT;
            if !dis.is_null() { unsafe { draw_owner_button(&*dis) }; return 1; }
            0
        }
        WM_COMMAND => {
            match (wp & 0xFFFF) as isize {
                ID_EXPLORER => launch_rel(hwnd, "rust-explorer.exe", "Rust Explorer"),
                ID_TASKMGR => launch_rel(hwnd, "rtaskmgr-win32.exe", "Rust TaskMgr"),
                ID_SHORTCUTS => launch_rel(hwnd, "rust-shortcuts.exe", "Rust Shortcuts"),
                ID_TOPBAR => launch_rel(hwnd, "topbar.exe", "Topbar (macOS Dock)"),
                ID_CHROME_RUST => launch_rel(hwnd, r"chrome-rust\chrome-rust.exe", "ChromeRust"),
                ID_TOGGLE_MAG => { let _ = toggle_mag(); update_labels(); }
                ID_TOGGLE_GLASS => { let _ = toggle_glass_appearance(); update_labels(); }
                ID_CONFIG => open_config(hwnd),
                ID_RESTORE => match restore_default_explorer_with_backup() {
                    Ok(m) => { update_labels(); msgbox(hwnd, "Khôi phục Explorer", &m, MB_ICONINFORMATION); }
                    Err(e) => { msgbox(hwnd, "Lỗi khôi phục Explorer", &e, MB_ICONWARNING); }
                },
                ID_OPT_IN => {
                    let rs_shell = exe_dir().join("rs-shell.exe");
                    if msgbox(hwnd, "Thay Shell (HKCU)", &format!("Đặt HKCU Winlogon\\Shell thành:\n{}\n(Không chạm HKLM). Tiếp tục?", rs_shell.display()), MB_YESNO | MB_ICONWARNING) == IDYES {
                        let _ = reg_delete_hkcu_value(HKCU_WINOS, "KeepTaskbar");
                        if let Ok(()) = set_opt_in_shell_with_backup(&rs_shell) {
                            update_labels();
                            if msgbox(hwnd, "WinOS Rust", "Đã bật Shell WinOS Rust. Chuyển giao diện ngay?", MB_YESNO | MB_ICONINFORMATION) == IDYES {
                                let _ = Command::new(&rs_shell).arg("--live-switch").current_dir(exe_dir()).spawn();
                            }
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            for slot in [&BG_BRUSH, &FONT_TITLE, &FONT_NORMAL, &FONT_BTN, &FONT_SMALL] {
                let h = slot.swap(0, Ordering::Relaxed);
                if h != 0 { unsafe { DeleteObject(h as _); } }
            }
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

unsafe fn add_label(parent: HWND, text: &str, x: i32, y: i32, w: i32, h: i32, id: isize, font: HFONT) -> HWND {
    let st = unsafe {
        CreateWindowExW(0, wide_str("STATIC").as_ptr(), wide_str(text).as_ptr(), WS_CHILD | WS_VISIBLE,
            sc(x), sc(y), sc(w), sc(h), parent, id as HMENU, GetModuleHandleW(ptr::null()), ptr::null())
    };
    if !font.is_null() { unsafe { SendMessageW(st, WM_SETFONT, font as WPARAM, 1) }; }
    st
}

unsafe fn add_button(parent: HWND, text: &str, x: i32, y: i32, w: i32, h: i32, id: isize) -> HWND {
    let b = unsafe {
        CreateWindowExW(0, wide_str("BUTTON").as_ptr(), wide_str(text).as_ptr(), WS_CHILD | WS_VISIBLE | BS_OWNERDRAW as u32,
            sc(x), sc(y), sc(w), sc(h), parent, id as HMENU, GetModuleHandleW(ptr::null()), ptr::null())
    };
    let font = FONT_BTN.load(Ordering::Relaxed) as HFONT;
    if !font.is_null() { unsafe { SendMessageW(b, WM_SETFONT, font as WPARAM, 1) }; }
    b
}

fn main() {
    unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--restore-explorer") {
        match restore_default_explorer_with_backup() {
            Ok(msg) => { if !args.iter().any(|a| a == "--silent") { msgbox(ptr::null_mut(), "Khôi phục Explorer", &msg, MB_ICONINFORMATION); } return; }
            Err(err) => { if !args.iter().any(|a| a == "--silent") { msgbox(ptr::null_mut(), "Lỗi", &err, MB_ICONWARNING); } std::process::exit(1); }
        }
    }
    let _ = winrust_common::config::ensure_user_config();
    if args.iter().any(|a| a == "--overlay-start") {
        let _ = reg_set_dword(HKEY_CURRENT_USER, HKCU_WINOS, "KeepTaskbar", 1);
        let dir = exe_dir();
        let topbar = dir.join("topbar.exe");
        if topbar.is_file() { let _ = Command::new(&topbar).arg("--keep-taskbar").current_dir(&dir).spawn(); }
        let shortcuts = dir.join("rust-shortcuts.exe");
        if shortcuts.is_file() { let _ = Command::new(&shortcuts).arg("--background").current_dir(&dir).spawn(); }
    }
    unsafe {
        let bg_brush = CreateSolidBrush(BG_COLOR);
        BG_BRUSH.store(bg_brush as isize, Ordering::Relaxed);
        let inst = GetModuleHandleW(ptr::null());
        let cls = wide_str("WinOSRustControlWnd");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst,
            lpszClassName: cls.as_ptr(),
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: bg_brush,
            ..mem::zeroed()
        });
        let hwnd = CreateWindowExW(
            0, cls.as_ptr(), wide_str("WinOS Rust Control Center").as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            160, 120, 496, 430, ptr::null_mut(), ptr::null_mut(), inst, ptr::null(),
        );
        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &dark as *const u32 as _, 4);
        let dpi = GetDpiForWindow(hwnd).max(96);
        CURRENT_DPI.store(dpi as isize, Ordering::Relaxed);
        let (f_t, f_n, f_b, f_s) = (make_font(14, FW_SEMIBOLD as i32, dpi), make_font(9, FW_NORMAL as i32, dpi), make_font(9, FW_SEMIBOLD as i32, dpi), make_font(8, FW_SEMIBOLD as i32, dpi));
        FONT_TITLE.store(f_t as isize, Ordering::Relaxed);
        FONT_NORMAL.store(f_n as isize, Ordering::Relaxed);
        FONT_BTN.store(f_b as isize, Ordering::Relaxed);
        FONT_SMALL.store(f_s as isize, Ordering::Relaxed);
        SetWindowPos(hwnd, ptr::null_mut(), 0, 0, sc(496), sc(430), SWP_NOMOVE | SWP_NOZORDER);

        add_label(hwnd, "WinOS Rust Control Center v1.0.0", 20, 14, 440, 28, ID_TITLE, f_t);
        STATUS_HWND.store(add_label(hwnd, &shell_status_text(), 20, 42, 440, 20, ID_STATUS, f_n) as isize, Ordering::Relaxed);

        add_label(hwnd, "TÙY CHỈNH NHANH MACOS DOCK", 20, 72, 440, 18, ID_SEC_MAC, f_s);
        let mb = add_button(hwnd, "", 20, 94, 214, 38, ID_TOGGLE_MAG);
        let gb = add_button(hwnd, "", 246, 94, 214, 38, ID_TOGGLE_GLASS);
        MAG_BTN_HWND.store(mb as isize, Ordering::Relaxed);
        GLASS_BTN_HWND.store(gb as isize, Ordering::Relaxed);

        add_label(hwnd, "ỨNG DỤNG CỐT LÕI", 20, 144, 440, 18, ID_SEC_APPS, f_s);
        add_button(hwnd, "Topbar (macOS Dock)", 20, 166, 214, 36, ID_TOPBAR);
        add_button(hwnd, "Rust Explorer", 246, 166, 214, 36, ID_EXPLORER);
        add_button(hwnd, "Rust TaskMgr", 20, 210, 214, 36, ID_TASKMGR);
        add_button(hwnd, "Rust Shortcuts", 246, 210, 214, 36, ID_SHORTCUTS);
        add_button(hwnd, "ChromeRust", 20, 254, 440, 36, ID_CHROME_RUST);

        add_button(hwnd, "Mở config.toml", 20, 302, 214, 34, ID_CONFIG);
        add_button(hwnd, "Bật thay Shell (HKCU)", 246, 302, 214, 34, ID_OPT_IN);
        add_button(hwnd, "Khôi phục Explorer mặc định (1-click)", 20, 344, 440, 38, ID_RESTORE);

        update_labels();
        ShowWindow(hwnd, SW_SHOWNORMAL);
        let mut msg = mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
