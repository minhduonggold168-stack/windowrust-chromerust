//! Stubbed in WinOS Rust (no glass cross-fade timer).
pub(crate) fn length_ms(_look: u8) -> u32 { 0 }
pub(crate) fn part(_elapsed_ms: u32, _total_ms: u32) -> u32 { 256 }
pub(crate) fn mix(_from: &[u32], to: &[u32], out: &mut [u32], _k: u32) {
    let n = to.len().min(out.len());
    out[..n].copy_from_slice(&to[..n]);
}
pub(crate) fn begin(_shown: &[u32], _last: &[u32], _was: &[u32], _baked: &[u32], frame: &[u32]) -> Vec<u32> {
    frame.to_vec()
}
pub(crate) fn carry(_from: &mut [u32], _last: &[u32], _frame: &[u32]) {}
