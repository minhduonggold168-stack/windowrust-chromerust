//! Stubbed in WinOS Rust (use native Windows Win+V clipboard history).
use windows_sys::Win32::Foundation::HWND;

pub(crate) const READ: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 73;

pub(crate) fn init(_hwnd: HWND) {}
pub(crate) fn invalidate() {}
pub(crate) fn is_open() -> bool { false }
pub(crate) fn forward_key(_vk: u16) {}
pub(crate) fn on_update(_hwnd: HWND) {}
pub(crate) fn read_done() {}
pub(crate) fn show(_hwnd: HWND, _cx: i32) {}
pub(crate) fn set_text(_hwnd: HWND, _text: &str) -> bool { false }
pub(crate) fn get_text_capped(_hwnd: HWND, _cap: usize) -> Option<String> { None }
