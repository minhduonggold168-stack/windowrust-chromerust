//! Stubbed in WinOS Rust.
use windows_sys::Win32::Foundation::HWND;

pub(crate) fn width() -> i32 { 0 }
pub(crate) fn poll(_hwnd: HWND) {}
pub(crate) fn place_tray(_left: i32, _right: i32, _top: i32, _bottom: i32) {}
pub(crate) fn keep_control(_hwnd: HWND) -> bool { false }
pub(crate) fn release(_hwnd: HWND) {}
pub(crate) fn tray_start(apps_end: i32, _sys_start: i32) -> i32 { apps_end }
