//! Stubbed in WinOS Rust.
use std::path::PathBuf;

pub(crate) const LOCK: u32 = 0;

pub(crate) fn locked() -> bool { false }
pub(crate) fn set_locked(_on: bool) {}
pub(crate) fn lock_file() -> PathBuf { PathBuf::new() }
pub(crate) fn arrange(_kind: crate::barmenu::Item) {}
pub(crate) fn undo() {}
pub(crate) fn undo_kind() -> Option<crate::barmenu::Item> { None }
