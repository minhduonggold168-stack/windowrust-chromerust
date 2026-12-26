//! Stubbed in WinOS Rust (eliminates SetupAPI polling thread).
#[derive(Clone, Hash, PartialEq, Debug)]
pub(crate) struct Dev {
    pub name: String,
    pub pct: u8,
    pub glyph: &'static str,
}

pub(crate) fn start() {}
pub(crate) fn list() -> Vec<Dev> { Vec::new() }
