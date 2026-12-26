//! Stubbed in WinOS Rust.
use windows_sys::Win32::Foundation::POINT;

pub(crate) fn on() -> bool { false }
pub(crate) fn under(_pt: POINT) -> bool { false }
pub(crate) fn top() -> Option<i32> { None }
pub(crate) fn short_lang(label: &str) -> String { label.to_string() }
pub(crate) fn update() {}
pub(crate) fn retop() {}
