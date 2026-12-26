//! Stubbed in WinOS Rust (use native Windows Win+Shift+S).
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::HWND;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NoticeBtn {
    Folder,
    Copy,
    Edit,
    Close,
    Prev,
    Next,
}

pub(super) struct Shot;

impl Shot {
    pub(super) fn take(_hwnd: HWND, _window: bool) -> Option<String> { None }
}

pub(crate) fn cfg() -> crate::shotcfg::Cfg { crate::shotcfg::Cfg::default() }
pub(crate) fn cfg_file() -> PathBuf { PathBuf::new() }
pub(crate) fn edit(_path: &Path) {}
pub(crate) fn editor_class() -> &'static str { "" }
pub(crate) fn folder() -> PathBuf { PathBuf::new() }
pub(crate) fn forget_notice() {}
pub(crate) fn notice_btn(_bar: HWND, _b: NoticeBtn) {}
pub(crate) fn notice_click(_bar: HWND) {}
pub(crate) fn notice_data() -> (String, String, String, usize, usize) {
    (String::new(), String::new(), String::new(), 0, 0)
}
pub(crate) fn notice_on() -> bool { false }
pub(crate) fn notice_remaining() -> f32 { 0.0 }
pub(crate) fn notice_tick(_bar: HWND) {}
pub(crate) fn notice_video() -> bool { false }
pub(crate) fn say(_bar: HWND, _text: &str) {}
pub(crate) fn screenshot() {}
pub(crate) fn screenshot_notice(_bar: HWND, _window: bool) {}
pub(crate) fn upload_notice(_bar: HWND) {}
pub(crate) fn clip_notice(_bar: HWND) {}
pub(crate) fn rec_notice(_bar: HWND) {}
