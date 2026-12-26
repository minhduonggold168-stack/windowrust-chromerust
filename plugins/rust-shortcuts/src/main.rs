#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]
//! WinRust Shortcuts: one window to view and change the shortcuts of every installed WinRust tool.
//! Follows the shared WinRust style and language live; changes are written to %APPDATA%\WinRust\shortcuts.txt and
//! broadcast (`WinRustShortcutsChanged`) so every running tool picks them up without a restart.
#[macro_use]
extern crate winrust_common;

mod paint;
mod state;
mod wndproc;

use paint::{frame, refresh_fonts};
use state::{any_installed, parse_cli_arg, tool_idx, App};
use std::{
    cell::RefCell,
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::GdiPlus::{GdiplusShutdown, GdiplusStartup, GdiplusStartupInput},
    System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
    UI::{
        HiDpi::{
            GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        },
        Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey},
        WindowsAndMessaging::*,
    },
};
use winrust_common::shortcuts::{self as sc, Tool, TOOLS};

const CLASS: &str = "WinRustShortcuts";
const DAEMON_CLASS: &str = "WinRustShortcutsDaemon";

thread_local! { pub(crate) static APP: RefCell<App> = RefCell::new(App::default()); }

pub(crate) const HOTKEY_RESTORE_EXPLORER_ID: i32 = 9001;

fn is_background_arg(args: &[&str]) -> bool {
    args.iter().any(|a| *a == "--background")
}

pub(crate) unsafe fn sync_emergency_hotkey(hwnd: HWND) {
    UnregisterHotKey(hwnd, HOTKEY_RESTORE_EXPLORER_ID);
    let s = sc::get(sc::Action::ShellRestoreExplorer);
    if !s.is_none() {
        RegisterHotKey(hwnd, HOTKEY_RESTORE_EXPLORER_ID, s.mods | MOD_NOREPEAT, s.vk);
    }
}

pub(crate) fn trigger_restore_explorer() {
    use std::{os::windows::process::CommandExt, process::Command};
    const NO_WINDOW: u32 = 0x0800_0000;
    for proc_name in ["rs-shell.exe", "topbar.exe", "reshell.exe"] {
        winrust_common::proc::pids(proc_name).into_iter().for_each(winrust_common::proc::kill);
    }
    let _ = winrust_common::settings::stop_rust_desktop_processes();
    if let Ok(me) = std::env::current_exe() {
        let launcher = me.with_file_name("winrust-launcher.exe");
        if launcher.is_file() {
            let _ = Command::new(&launcher)
                .args(["--restore-explorer", "--silent"])
                .creation_flags(NO_WINDOW)
                .spawn();
            return;
        }
        let _ = Command::new("reg")
            .args(["delete", r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "/v", "Shell", "/f"])
            .creation_flags(NO_WINDOW)
            .status();
        let topbar = me.with_file_name("topbar.exe");
        if topbar.is_file() {
            let _ = Command::new(&topbar).arg("--restore").creation_flags(NO_WINDOW).status();
        }
    } else {
        let _ = Command::new("reg")
            .args(["delete", r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "/v", "Shell", "/f"])
            .creation_flags(NO_WINDOW)
            .status();
    }
    winrust_common::settings::show_explorer_taskbar();
    winrust_common::settings::ensure_explorer_shell();
    winrust_common::settings::show_explorer_taskbar();
}

unsafe extern "system" fn daemon_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == sc::msg() {
        sc::reload();
        sync_emergency_hotkey(hwnd);
        return 0;
    }
    if msg == WM_HOTKEY && wp as i32 == HOTKEY_RESTORE_EXPLORER_ID {
        trigger_restore_explorer();
        return 0;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn run_background_daemon() {
    sc::reload();
    unsafe {
        if !FindWindowW(wide(DAEMON_CLASS).as_ptr(), null()).is_null() {
            return;
        }
        let (inst, cls) = (GetModuleHandleW(null()), wide(DAEMON_CLASS));
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(daemon_proc),
            hInstance: inst,
            lpszClassName: cls.as_ptr(),
            ..zeroed()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        sc::allow_broadcast(hwnd as _);
        sync_emergency_hotkey(hwnd);
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn focus_existing(arg: &str) -> bool {
    unsafe {
        let h = FindWindowW(wide(CLASS).as_ptr(), null());
        if h.is_null() {
            return false;
        }
        if !arg.is_empty() {
            let bytes = arg.as_bytes();
            let cds = COPYDATASTRUCT { dwData: 0, cbData: bytes.len() as u32, lpData: bytes.as_ptr() as *mut _ };
            SendMessageW(h, WM_COPYDATA, 0, &cds as *const _ as isize);
        }
        ShowWindow(h, if IsIconic(h) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(h);
        true
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if is_background_arg(&arg_refs) {
        run_background_daemon();
        return;
    }
    let arg = args.first().cloned().unwrap_or_default();
    if focus_existing(&arg) {
        return;
    }
    let (init_tool, force_all) = parse_cli_arg(&arg);
    sc::reload();
    let table = sc::snapshot();
    let installed = TOOLS.map(Tool::is_installed);
    let show_all = force_all || !any_installed(&installed) || init_tool.is_some_and(|tl| !installed[tool_idx(tl)]);

    unsafe {
        let (mut token, mut input): (usize, GdiplusStartupInput) = (0, zeroed());
        input.GdiplusVersion = 1;
        GdiplusStartup(&mut token, &input, null_mut());
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            SetProcessDPIAware();
        }
        let dpi = GetDpiForSystem() as i32;
        APP.with_borrow_mut(|a| {
            a.dpi = dpi;
            a.table = table;
            a.installed = installed;
            a.nav = init_tool;
            a.show_all = show_all;
        });
        refresh_fonts();
        let (inst, cls) = (GetModuleHandleW(null()), wide(CLASS));
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc::proc),
            hInstance: inst,
            hIcon: LoadIconW(inst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: cls.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&wc);
        let title = wide(t!("Горячие клавиши WinRust", "WinRust Shortcuts", ja: "WinRust ショートカット", pt: "Atalhos da WinRust", zh: "WinRust 快捷键设置", tw: "WinRust 快速鍵", uk: "Гарячі клавіші WinRust"));
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN | WS_VSCROLL,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            960 * dpi / 96,
            640 * dpi / 96,
            null_mut(),
            null_mut(),
            inst,
            null(),
        );
        if !hwnd.is_null() {
            let win_dpi = GetDpiForWindow(hwnd) as i32;
            if win_dpi > 0 && win_dpi != dpi {
                APP.with_borrow_mut(|a| a.dpi = win_dpi);
                refresh_fonts();
                SetWindowPos(hwnd, null_mut(), 0, 0, 960 * win_dpi / 96, 640 * win_dpi / 96, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            sc::allow_broadcast(hwnd as _);
            sync_emergency_hotkey(hwnd);
            ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, null_mut());
            ChangeWindowMessageFilterEx(hwnd, winrust_common::style::msg(), MSGFLT_ALLOW, null_mut());
            frame(hwnd);
        }
        let mut m: MSG = zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            let translate = match m.message {
                WM_KEYDOWN => APP.with_borrow(|a| state::should_translate_key(a, false)),
                WM_SYSKEYDOWN => APP.with_borrow(|a| state::should_translate_key(a, true)),
                _ => true,
            };
            if translate {
                TranslateMessage(&m);
            }
            DispatchMessageW(&m);
        }
        if token != 0 {
            GdiplusShutdown(token);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn background_flag_selects_headless_daemon() {
        assert!(super::is_background_arg(&["--background"]));
        assert!(!super::is_background_arg(&["topbar"]));
        assert!(!super::is_background_arg(&[]));
    }
}
