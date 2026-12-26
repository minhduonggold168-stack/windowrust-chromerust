//! Stubbed in WinOS Rust (zero DWM frame-bounds polling).
use super::*;

#[derive(Clone, Copy)]
pub(crate) struct SnapMember {
    pub hwnd: HWND,
    pub rect: RECT,
}

#[derive(Clone)]
pub(crate) struct SnapGroup {
    pub work: RECT,
    pub members: Vec<SnapMember>,
}

pub(crate) fn refresh() {}
pub(crate) fn remove_window(_w: HWND) {}
pub(crate) fn project_pane(_c: [i32; 4], _w: [i32; 4], _p: [i32; 4], _gap: i32) -> Option<[i32; 4]> { None }
pub(crate) fn groups_for_windows(_wins: &[HWND]) -> Vec<SnapGroup> { Vec::new() }
