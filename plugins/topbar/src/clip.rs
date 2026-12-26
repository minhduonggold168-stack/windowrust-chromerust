//! Stubbed in WinOS Rust (use native Windows Win+Shift+S).
use windows_sys::Win32::Foundation::HWND;

pub(crate) const DONE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 71;

pub(crate) mod hint {
    use windows_sys::Win32::Foundation::HWND;
    pub(crate) fn dismiss() {}
    pub(crate) fn show(_bar: HWND, _video: bool) {}
}

pub(crate) mod pin {
    pub(crate) fn global(_kind: usize) {}
}

pub(crate) fn running() -> bool { false }
pub(crate) fn start(_video: bool) {}
pub(crate) fn run(_video: bool) {}
pub(crate) fn text_notice(_bar: HWND) {}
