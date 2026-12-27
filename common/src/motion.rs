//! Unified minimal motion constants and easing for WinOS Rust.
//! Respects Windows' "Animation effects" switch (`SPI_GETCLIENTAREAANIMATION`) and the optional
//! `%ProgramData%\WinOSRust\reduce-motion.txt` override (`1`/`true`/`on` disables all animations).
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Unified hover transition duration (60–80 ms).
pub const HOVER_MS: f32 = 75.0;
/// Unified hover tooltip delay (250–350 ms).
pub const TOOLTIP_DELAY_MS: u32 = 300;
/// Unified panel transition duration (Start Menu, Task View, Tray flyout, Settings tabs: 120–150 ms).
pub const PANEL_MS: f32 = 135.0;
/// Crisp click press feedback duration.
pub const PRESS_MS: f32 = 140.0;
/// 60 FPS animation frame interval cap.
pub const FRAME_MS: u32 = 16;

/// Single cubic ease-out curve used across WinOS Rust.
pub fn ease_out(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

static ON: AtomicBool = AtomicBool::new(true);
static READ_AT: AtomicU64 = AtomicU64::new(0);

fn reduce_motion_file_on() -> bool {
    let Some(dir) = crate::style::data_dir() else { return false };
    let Ok(text) = std::fs::read_to_string(dir.join("reduce-motion.txt")) else { return false };
    matches!(text.trim().to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes")
}

/// Whether animations are enabled (Windows animation effects ON and reduce-motion override OFF).
pub fn enabled() -> bool {
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let now = unsafe { GetTickCount64() };
    let at = READ_AT.load(Relaxed);
    if at == 0 || now.saturating_sub(at) >= 1000 {
        let mut on = 1i32;
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
        let allowed = on != 0 && !reduce_motion_file_on();
        ON.store(allowed, Relaxed);
        READ_AT.store(now, Relaxed);
    }
    ON.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_out_and_constants_stay_in_spec() {
        assert_eq!(ease_out(-0.5), 0.0);
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert!(ease_out(0.2) < ease_out(0.5) && ease_out(0.5) < ease_out(0.8));
        assert!(ease_out(0.5) > 0.5, "ease-out must decelerate");
        assert!((60.0..=80.0).contains(&HOVER_MS));
        assert!((250..=350).contains(&TOOLTIP_DELAY_MS));
        assert!((120.0..=150.0).contains(&PANEL_MS));
        assert_eq!(FRAME_MS, 16);
    }
}
