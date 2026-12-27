#![windows_subsystem = "windows"]
//! WinRust per-user launcher with 1-click "Khôi phục Explorer mặc định" and explicit manual opt-in shell switch.
use std::{
    env,
    ffi::OsStr,
    path::PathBuf,
    process::Command,
    ptr,
};
#[cfg(feature = "winos-ui")]
use windows_sys::Win32::UI::WindowsAndMessaging::BS_GROUPBOX;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{DEFAULT_GUI_FONT, GetStockObject},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HMENU,
        IDC_ARROW, IDYES, LoadCursorW, MB_ICONINFORMATION, MB_ICONWARNING, MB_YESNO, MessageBoxW,
        PostQuitMessage, RegisterClassW, SW_SHOWNORMAL, SendMessageW, ShowWindow, TranslateMessage,
        WM_COMMAND, WM_DESTROY, WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX,
        WS_SYSMENU, WS_VISIBLE,
    },
};
use winrust_setup::{current_winlogon_shell, restore_default_explorer, set_opt_in_shell, wide_str};

const ID_EXPLORER: isize = 101;
const ID_TASKMGR: isize = 102;
const ID_PHOTOVIEW: isize = 103;
const ID_WINTOOLS: isize = 104;
const ID_SETTINGS: isize = 105;
const ID_SHORTCUTS: isize = 106;
#[cfg(feature = "winos-ui")]
const ID_TOPBAR: isize = 107;
const ID_CONFIG: isize = 108;
#[cfg(feature = "winos-ui")]
const ID_OXID_SETTINGS: isize = 109;
const ID_RESTORE: isize = 201;
const ID_OPT_IN: isize = 202;

static mut STATUS_HWND: HWND = ptr::null_mut();

fn exe_dir() -> PathBuf {
    env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn msgbox(hwnd: HWND, title: &str, body: &str, flags: u32) -> i32 {
    let t = wide_str(title);
    let b = wide_str(body);
    unsafe { MessageBoxW(hwnd, b.as_ptr(), t.as_ptr(), flags) }
}

fn shell_status_text() -> String {
    match current_winlogon_shell() {
        Some(val) if !val.trim().is_empty() => format!("Shell tùy chỉnh (HKCU): {val}"),
        _ => "Shell hiện tại: Windows Explorer mặc định".to_string(),
    }
}

unsafe fn update_status() {
    let h = unsafe { STATUS_HWND };
    if !h.is_null() {
        let s = wide_str(&shell_status_text());
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW(h, s.as_ptr());
        }
    }
}

fn launch_sibling(hwnd: HWND, name: &str) {
    let path = exe_dir().join(name);
    if !path.is_file() {
        msgbox(
            hwnd,
            "WinRust Launcher",
            &format!("Không tìm thấy {name} cạnh launcher:\n{}", path.display()),
            MB_ICONWARNING,
        );
        return;
    }
    if let Err(e) = Command::new(&path).current_dir(exe_dir()).spawn() {
        msgbox(
            hwnd,
            "WinRust Launcher",
            &format!("Không khởi chạy được {name}: {e}"),
            MB_ICONWARNING,
        );
    }
}

fn open_config(hwnd: HWND) {
    match winrust_common::config::ensure_user_config() {
        Some(cfg_path) => {
            if let Err(e) = Command::new("notepad.exe").arg(&cfg_path).spawn() {
                msgbox(
                    hwnd,
                    "WinRust Launcher",
                    &format!("Không mở được config.toml: {e}"),
                    MB_ICONWARNING,
                );
            }
        }
        None => {
            msgbox(
                hwnd,
                "WinRust Launcher",
                "Không xác định được thư mục %APPDATA%\\WinRust\\config.toml.",
                MB_ICONWARNING,
            );
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wp & 0xFFFF) as isize;
            match id {
                ID_EXPLORER => launch_sibling(hwnd, "rust-explorer.exe"),
                ID_TASKMGR => launch_sibling(hwnd, "rtaskmgr-win32.exe"),
                ID_PHOTOVIEW => launch_sibling(hwnd, "photoview.exe"),
                ID_WINTOOLS => launch_sibling(hwnd, "wintools.exe"),
                ID_SETTINGS => launch_sibling(hwnd, "rust-settings.exe"),
                ID_SHORTCUTS => launch_sibling(hwnd, "rust-shortcuts.exe"),
                #[cfg(feature = "winos-ui")]
                ID_OXID_SETTINGS => launch_sibling(hwnd, "oxid-settings.exe"),
                #[cfg(feature = "winos-ui")]
                ID_TOPBAR => launch_sibling(hwnd, "topbar.exe"),
                ID_CONFIG => open_config(hwnd),
                ID_RESTORE => match restore_default_explorer() {
                    Ok(m) => {
                        unsafe { update_status() };
                        msgbox(hwnd, "Khôi phục Explorer", &m, MB_ICONINFORMATION);
                    }
                    Err(e) => {
                        msgbox(hwnd, "Lỗi khôi phục Explorer", &e, MB_ICONWARNING);
                    }
                },
                ID_OPT_IN => {
                    let rs_shell = exe_dir().join("rs-shell.exe");
                    let answer = msgbox(
                        hwnd,
                        "Xác nhận thay Shell (Opt-in thủ công)",
                        &format!(
                            "Bạn sắp đặt HKCU\\Software\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon\\Shell thành:\n{}\n\nCó hiệu lực ở lần đăng nhập sau. Bất kỳ lúc nào bạn cũng có thể bấm \"Khôi phục Explorer mặc định\".\n\nTiếp tục?",
                            rs_shell.display()
                        ),
                        MB_YESNO | MB_ICONWARNING,
                    );
                    if answer == IDYES {
                        match set_opt_in_shell(&rs_shell) {
                            Ok(()) => {
                                unsafe { update_status() };
                                msgbox(
                                    hwnd,
                                    "WinRust Launcher",
                                    "Đã bật thay Shell thủ công (HKCU). Đăng xuất/đăng nhập lại để áp dụng.",
                                    MB_ICONINFORMATION,
                                );
                            }
                            Err(e) => {
                                msgbox(hwnd, "Không thể đặt Shell", &e, MB_ICONWARNING);
                            }
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

unsafe fn add_button(parent: HWND, text: &str, x: i32, y: i32, w: i32, h: i32, id: isize) -> HWND {
    let cls = wide_str("BUTTON");
    let txt = wide_str(text);
    let inst = unsafe { GetModuleHandleW(ptr::null()) };
    let b = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON as u32,
            x,
            y,
            w,
            h,
            parent,
            id as HMENU,
            inst,
            ptr::null(),
        )
    };
    let font = unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    unsafe { SendMessageW(b, WM_SETFONT, font as WPARAM, 1) };
    b
}

#[cfg(feature = "winos-ui")]
unsafe fn add_groupbox(parent: HWND, text: &str, x: i32, y: i32, w: i32, h: i32) -> HWND {
    let cls = wide_str("BUTTON");
    let txt = wide_str(text);
    let inst = unsafe { GetModuleHandleW(ptr::null()) };
    let g = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | BS_GROUPBOX as u32,
            x,
            y,
            w,
            h,
            parent,
            ptr::null_mut(),
            inst,
            ptr::null(),
        )
    };
    let font = unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    unsafe { SendMessageW(g, WM_SETFONT, font as WPARAM, 1) };
    g
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--restore-explorer") {
        match restore_default_explorer() {
            Ok(msg) => {
                if !args.iter().any(|a| a == "--silent") {
                    msgbox(ptr::null_mut(), "Khôi phục Explorer", &msg, MB_ICONINFORMATION);
                }
                return;
            }
            Err(err) => {
                if !args.iter().any(|a| a == "--silent") {
                    msgbox(ptr::null_mut(), "Lỗi khôi phục Explorer", &err, MB_ICONWARNING);
                }
                std::process::exit(1);
            }
        }
    }

    let _ = winrust_common::config::ensure_user_config();
    let _ = OsStr::new("");

    unsafe {
        let inst = GetModuleHandleW(ptr::null());
        let cls = wide_str("WinRustLauncherWnd");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: inst,
            lpszClassName: cls.as_ptr(),
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            ..std::mem::zeroed()
        });
        let title = wide_str("WinRust Launcher (Per-User)");
        #[cfg(feature = "winos-ui")]
        let win_h = 414;
        #[cfg(not(feature = "winos-ui"))]
        let win_h = 342;
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            160,
            120,
            460,
            win_h,
            ptr::null_mut(),
            ptr::null_mut(),
            inst,
            ptr::null(),
        );
        let static_cls = wide_str("STATIC");
        let font = GetStockObject(DEFAULT_GUI_FONT);

        let st = CreateWindowExW(
            0,
            static_cls.as_ptr(),
            wide_str(&shell_status_text()).as_ptr(),
            WS_CHILD | WS_VISIBLE,
            16,
            12,
            415,
            24,
            hwnd,
            ptr::null_mut(),
            inst,
            ptr::null(),
        );
        SendMessageW(st, WM_SETFONT, font as WPARAM, 1);
        STATUS_HWND = st;

        add_button(hwnd, "WinRust Explorer", 16, 46, 200, 32, ID_EXPLORER);
        add_button(hwnd, "Task Manager (WinRust)", 228, 46, 200, 32, ID_TASKMGR);
        add_button(hwnd, "PhotoView", 16, 86, 200, 32, ID_PHOTOVIEW);
        add_button(hwnd, "WinTools (Player/Notepad)", 228, 86, 200, 32, ID_WINTOOLS);
        add_button(hwnd, "Rust Settings", 16, 126, 200, 32, ID_SETTINGS);
        add_button(hwnd, "Rust Shortcuts", 228, 126, 200, 32, ID_SHORTCUTS);
        add_button(hwnd, "Mở config.toml", 16, 166, 412, 32, ID_CONFIG);

        #[cfg(feature = "winos-ui")]
        let (restore_y, opt_in_y) = {
            add_groupbox(hwnd, "Tùy chọn giao diện WinOS (macOS Dock)", 16, 208, 412, 66);
            add_button(hwnd, "Oxid Settings (macOS Dock)", 28, 232, 190, 32, ID_OXID_SETTINGS);
            add_button(hwnd, "Topbar", 226, 232, 190, 32, ID_TOPBAR);
            (286, 330)
        };
        #[cfg(not(feature = "winos-ui"))]
        let (restore_y, opt_in_y) = (214, 258);

        add_button(
            hwnd,
            "Khôi phục Explorer mặc định (1-click)",
            16,
            restore_y,
            412,
            36,
            ID_RESTORE,
        );
        add_button(
            hwnd,
            "Bật thay Shell (Opt-in thủ công)",
            16,
            opt_in_y,
            412,
            32,
            ID_OPT_IN,
        );

        ShowWindow(hwnd, SW_SHOWNORMAL);
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
