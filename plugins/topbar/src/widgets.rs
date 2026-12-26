//! Stubbed in WinOS Rust (zero background widget polling).
use windows_sys::Win32::Graphics::Gdi::HDC;

pub(crate) fn width() -> i32 { 0 }
pub(crate) fn meter_width() -> i32 { 0 }
pub(crate) fn ram_cx(x0: i32) -> i32 { x0 }
pub(crate) fn ram_hit(_x: i32) -> bool { false }
pub(crate) fn poll() -> bool { false }
pub(crate) fn cpu_tip() -> String { String::new() }
pub(crate) fn island_stats() -> String { String::new() }
pub(crate) fn paint(_dc: HDC, _x: i32, _top: i32, _bot: i32) {}
