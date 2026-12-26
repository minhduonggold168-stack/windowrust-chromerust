//! Stubbed in WinOS Rust (native Windows capture hotkeys pass straight through).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Snip {
    Region,
    Screen,
    Window,
}

pub(crate) fn external_capture_running() -> bool { false }
pub(crate) fn watch_external_capture() {}
pub(crate) fn records(_no_snip: bool, _sc: winrust_common::shortcuts::Shortcut, _mods: u32, _vk: u32) -> bool { false }
pub(crate) fn owned(
    _no_snip: bool,
    _ext: bool,
    _explorer_up: bool,
    _shot_always: bool,
    _shot: winrust_common::shortcuts::Shortcut,
    _snip: winrust_common::shortcuts::Shortcut,
    _mods: u32,
    _vk: u32,
    _down0: bool,
) -> Option<Snip> {
    None
}
