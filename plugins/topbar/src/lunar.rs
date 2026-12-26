//! Stubbed in WinOS Rust.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Lunar {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub leap: bool,
}

pub(crate) fn from_solar(_y: i32, _m: u32, _d: u32) -> Option<Lunar> { None }
pub(crate) fn cell_label(_l: &Lunar, _traditional: bool) -> String { String::new() }
pub(crate) fn full_label(_l: &Lunar, _traditional: bool) -> String { String::new() }
