//! Stubbed in WinOS Rust (use Task Manager directly for zero idle polling overhead).
#[derive(Clone, Default)]
pub(crate) struct RamSnapshot {
    pub total_mb: u64,
    pub used_mb: u64,
    pub avail_mb: u64,
}

pub(crate) fn latest() -> RamSnapshot { RamSnapshot::default() }
pub(crate) fn toggle_popover(_cx: i32, _bar_top: i32) {}
