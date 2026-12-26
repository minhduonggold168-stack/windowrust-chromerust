//! Lightweight settings shim in WinOS Rust: routes the gear button to `winos-launcher.exe`.
use super::*;

pub(crate) fn style_name(_s: i18n::style::Style) -> &'static str { "macOS / WinOS" }
pub(crate) fn side_name(s: i18n::style::Side) -> &'static str {
    match s {
        i18n::style::Side::Bottom => "Bottom",
        i18n::style::Side::Top => "Top",
        i18n::style::Side::Left => "Left",
        i18n::style::Side::Right => "Right",
    }
}
pub(crate) fn size_name(n: u8) -> &'static str {
    match n % 4 {
        0 => "Compact",
        1 => "Default",
        2 => "Large",
        _ => "Mini",
    }
}

pub(crate) fn invalidate() {}
pub(crate) unsafe fn relook(moved: bool) {
    let bar = BAR.load(Relaxed) as HWND;
    if bar.is_null() {
        return;
    }
    unsafe {
        place(bar);
        if moved {
            bar_anim(bar);
        }
        apply_opacity(bar);
        InvalidateRect(bar, null(), 0);
    }
}
pub(crate) fn apply_opacity(_hwnd: HWND) {}
pub(crate) fn mark_autostart_done() {}
pub(crate) fn record_key(_vk: u32) -> bool { false }
pub(crate) fn ask_color(_hwnd: HWND, _current: u32) -> Option<u32> { None }

pub(crate) fn bar_settings() {
    if let Ok(me) = std::env::current_exe() {
        let launcher = me.with_file_name("winos-launcher.exe");
        if launcher.is_file() {
            let _ = std::process::Command::new(&launcher)
                .current_dir(me.parent().unwrap_or(std::path::Path::new(".")))
                .spawn();
        }
    }
}
