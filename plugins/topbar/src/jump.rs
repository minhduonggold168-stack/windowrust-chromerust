//! Stubbed in WinOS Rust.
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

#[derive(Clone)]
pub struct Item {
    pub title: String,
    pub target: String,
    pub args: String,
    pub icon: HICON,
}

#[derive(Clone)]
pub struct Group {
    pub name: Option<String>,
    pub items: Vec<Item>,
}

pub fn for_exe(_exe: &str) -> Vec<Group> { Vec::new() }
