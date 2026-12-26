//! Stubbed in WinOS Rust (use native Windows screen recording).
pub(crate) const DONE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 72;

pub(crate) mod plan {
    pub(crate) fn grow<T>(_: &mut Vec<T>) {}
}

pub(crate) fn running() -> bool { false }
pub(crate) fn start(_r: windows_sys::Win32::Foundation::RECT) {}
pub(crate) fn stop() {}
pub(crate) fn stop_text() -> &'static str { "" }
pub(crate) fn finish() {}
