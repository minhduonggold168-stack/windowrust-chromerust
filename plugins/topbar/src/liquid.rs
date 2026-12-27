//! Fast zero-stall frosted macOS glass for WinOS Rust.
//! Zero WGPU, zero `rust-glass`, zero `BitBlt`, zero `DwmFlush()` stalls:
//! surfaces are baked once per `(w, h, radius, mat, tint, light)` into premultiplied BGRA
//! with subtle top luminance sheen, crisp 1 px inner specular rim, and smooth AA rounded corners.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Mat {
    Bar,
    Panel,
    Label,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Key {
    w: i32,
    h: i32,
    radius: i32,
    mat: u8,
    tint: u8,
    light: bool,
}

#[derive(Default)]
struct Cache {
    key: Key,
    baked: Vec<u32>,
    spans: Vec<(i32, i32)>,
}

thread_local! {
    static CACHE: RefCell<HashMap<isize, Cache>> = RefCell::new(HashMap::new());
    static FRAME: Cell<(isize, *mut u32, i32, i32)> = const { Cell::new((0, null_mut(), 0, 0)) };
}

pub(crate) static PICTURE: OnceLock<std::path::PathBuf> = OnceLock::new();

pub(crate) fn gpu_liquid_enabled() -> bool { false }
pub(crate) fn warm() {}
pub(crate) fn refresh(_hwnd: HWND) {}
pub(crate) fn home(_at: Option<(i32, i32)>) {}
pub(crate) fn aside(_hwnd: HWND) {}
pub(crate) fn note(_what: &str) {}
pub(crate) unsafe fn tilt(_hwnd: HWND, _k: f32) {}

pub(crate) fn forget(hwnd: HWND) {
    CACHE.with_borrow_mut(|c| c.remove(&(hwnd as isize)));
}

pub(crate) struct Span;
impl Span {
    pub(crate) fn new(_what: &'static str) -> Self { Self }
}

pub(crate) struct Frame;
pub(crate) fn frame(dc: HDC, bits: *mut u32, w: i32, h: i32) -> Frame {
    FRAME.set((dc as isize, bits, w, h));
    Frame
}
impl Drop for Frame {
    fn drop(&mut self) { FRAME.set((0, null_mut(), 0, 0)); }
}

fn flat_rgb(mat: Mat, light: bool) -> (f32, f32, f32) {
    match (mat, light) {
        (Mat::Label, true) => (248.0, 248.0, 252.0),
        (Mat::Label, false) => (36.0, 36.0, 42.0),
        (_, true) => (244.0, 246.0, 250.0),
        (_, false) => (24.0, 25.0, 30.0),
    }
}

/// Premultiplied BGRA macOS vibrancy surface: translucent base, gentle top sheen,
/// crisp 1 px inner specular hairline, and anti-aliased rounded corners.
pub(crate) fn bake_frosted(w: i32, h: i32, radius: i32, mat: Mat, tint_pct: u8, light: bool) -> (Vec<u32>, Vec<(i32, i32)>) {
    let r = radius.clamp(0, w.min(h) / 2);
    let rf = r as f32;
    let (br, bg, bb) = flat_rgb(mat, light);
    let t = tint_pct.min(100) as f32 / 100.0;
    let base_a = match (mat, light) {
        (Mat::Label, true) => 0.96,
        (Mat::Label, false) => 0.96,
        // High-opacity frosted panel fallback: prevent browser text/images behind Start Menu from bleeding through.
        (Mat::Panel, true) => (0.95 + 0.03 * t).clamp(0.94, 0.98),
        (Mat::Panel, false) => (0.95 + 0.03 * t).clamp(0.94, 0.98),
        (Mat::Bar, true) => (0.86 + 0.08 * t).clamp(0.84, 0.94),
        (Mat::Bar, false) => (0.86 + 0.08 * t).clamp(0.84, 0.94),
    };
    let (spec_rgb, spec_a) = if light { (255.0f32, 0.30f32) } else { (255.0f32, 0.18f32) };
    let hi_peak = if mat == Mat::Label { 0.0 } else if light { 0.14 } else { 0.08 };

    let mut px = vec![0u32; (w * h) as usize];
    let mut spans = vec![(0, w); h as usize];
    let (wf, hf) = (w as f32, h as f32);
    for y in 0..h {
        let py = y as f32 + 0.5;
        let top_hi = (1.0 - (py / (hf * 0.28).max(1.0)).clamp(0.0, 1.0)).powi(2) * hi_peak;
        let in_corner_y = y < r || y >= h - r;
        let mut first = if in_corner_y && r > 0 { r } else { 0 };
        let cy = if y < r { rf } else if y >= h - r { hf - rf } else { py };
        let row = &mut px[(y * w) as usize..((y + 1) * w) as usize];
        for x in 0..w {
            let fx = x as f32 + 0.5;
            let dist = if r > 0 && (x < r || x >= w - r) && in_corner_y {
                let cx = if x < r { rf } else { wf - rf };
                ((fx - cx).powi(2) + (py - cy).powi(2)).sqrt() - rf
            } else {
                (-fx).max(fx - wf).max((-py).max(py - hf))
            };
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.003 {
                continue;
            }
            if in_corner_y && cov >= 0.996 {
                first = first.min(x);
            }
            let (mut cr, mut cg, mut cb) = (br, bg, bb);
            if top_hi > 0.001 {
                let inv = 1.0 - top_hi;
                cr = cr * inv + 255.0 * top_hi;
                cg = cg * inv + 255.0 * top_hi;
                cb = cb * inv + 255.0 * top_hi;
            }
            let border = if dist >= -1.25 && dist < 0.0 { spec_a } else { 0.0 };
            let out_a = (base_a + border * (1.0 - base_a)) * cov;
            let mix = |c: f32| ((spec_rgb * border + c * base_a * (1.0 - border)) * cov).round().clamp(0.0, 255.0) as u32;
            let a_u = (out_a * 255.0).round().clamp(0.0, 255.0) as u32;
            row[x as usize] = (a_u << 24) | (mix(cr) << 16) | (mix(cg) << 8) | mix(cb);
        }
        if in_corner_y && r > 0 {
            spans[y as usize] = (first, (w - first).max(first));
        }
    }
    (px, spans)
}

pub(crate) unsafe fn base(hwnd: HWND, bits: *mut u32, w: i32, h: i32, radius: i32, mat: Mat, _live: bool) {
    if bits.is_null() || w <= 0 || h <= 0 {
        return;
    }
    let frame = std::slice::from_raw_parts_mut(bits, (w * h) as usize);
    let cfg = winrust_common::style::glass_cfg();
    let light = winrust_common::style::mac_light();
    let key = Key { w, h, radius, mat: mat as u8, tint: cfg.tint, light };
    CACHE.with_borrow_mut(|c| {
        if c.len() > 8 {
            c.retain(|&k, _| k == hwnd as isize || unsafe { IsWindow(k as HWND) != 0 });
        }
        let e = c.entry(hwnd as isize).or_default();
        if e.key != key || e.baked.len() != frame.len() {
            let (baked, spans) = bake_frosted(w, h, radius, mat, cfg.tint, light);
            e.baked = baked;
            e.spans = spans;
            e.key = key;
        }
        frame.copy_from_slice(&e.baked);
    });
}

fn reconcile_alpha(frame: &mut [u32], baked: &[u32], spans: &[(i32, i32)], w: usize, h: usize) {
    if baked.len() != frame.len() || spans.len() != h {
        frame.iter_mut().for_each(|p| *p |= 0xFF00_0000);
        return;
    }
    for y in 0..h {
        let (a, b) = spans[y];
        let a = (a as usize).min(w);
        let b = (b as usize).clamp(a, w);
        let row = &mut frame[y * w..(y + 1) * w];
        let cut = &baked[y * w..(y + 1) * w];
        row[..a].copy_from_slice(&cut[..a]);
        row[b..].copy_from_slice(&cut[b..]);
        for (p, &bg) in row[a..b].iter_mut().zip(&cut[a..b]) {
            if *p != bg && (*p >> 24) == 0 {
                *p |= 0xFF00_0000;
            }
        }
    }
}

pub(crate) unsafe fn finish(hwnd: HWND, bits: *mut u32, w: i32, h: i32) {
    if bits.is_null() || w <= 0 || h <= 0 {
        return;
    }
    unsafe { GdiFlush() };
    let frame = unsafe { std::slice::from_raw_parts_mut(bits, (w * h) as usize) };
    CACHE.with_borrow(|c| {
        if let Some(e) = c.get(&(hwnd as isize)) {
            reconcile_alpha(frame, &e.baked, &e.spans, w as usize, h as usize);
        }
    });
}

fn write_bmp(file: &std::path::Path, frame: &[u32], w: i32, h: i32) {
    let bytes = frame.len() as u32 * 4;
    let mut out = Vec::with_capacity(54 + bytes as usize);
    out.extend_from_slice(b"BM");
    for v in [54 + bytes, 0, 54, 40, w as u32, (-h) as u32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&[1, 0, 32, 0]);
    for v in [0u32, bytes, 2835, 2835, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend(frame.iter().flat_map(|p| p.to_le_bytes()));
    let _ = std::fs::write(file, out);
}

pub(crate) unsafe fn present(hwnd: HWND, dc: HDC, bits: *mut u32, w: i32, h: i32) {
    if bits.is_null() || w <= 0 || h <= 0 {
        return;
    }
    unsafe { finish(hwnd, bits, w, h) };
    if let Some(file) = PICTURE.get() {
        let frame = unsafe { std::slice::from_raw_parts(bits, (w * h) as usize) };
        write_bmp(file, frame, w, h);
        return;
    }
    let mut wr: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(hwnd, &mut wr) };
    let size = SIZE { cx: w, cy: h };
    let src = POINT { x: 0, y: 0 };
    let dst = POINT { x: wr.left, y: wr.top };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe { UpdateLayeredWindow(hwnd, null_mut(), &dst, &size, dc, &src, 0, &blend, ULW_ALPHA) };
}

pub(crate) unsafe fn adopt(hwnd: HWND) {
    let key = crate::wide("liquid");
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if GetPropW(hwnd, key.as_ptr()).is_null() || ex & WS_EX_LAYERED as isize == 0 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED as isize));
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED as isize);
            SetPropW(hwnd, key.as_ptr(), 1 as _);
        }
    }
}

pub(crate) unsafe fn release(hwnd: HWND) {
    let key = crate::wide("liquid");
    unsafe {
        if !GetPropW(hwnd, key.as_ptr()).is_null() {
            RemovePropW(hwnd, key.as_ptr());
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED as isize));
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED as isize);
            forget(hwnd);
        }
    }
}

#[inline]
fn blend_px(p: &mut u32, src: [f32; 3], a: f32) {
    if a >= 0.996 {
        *p = 0xFF00_0000 | (src[2] as u32) << 16 | (src[1] as u32) << 8 | src[0] as u32;
    } else if a > 0.003 {
        let d = *p;
        let da = ((d >> 24) & 255) as f32 / 255.0;
        let out_a = a + da * (1.0 - a);
        let inv = 1.0 - a;
        let m = |dc: u32, sc: f32| (sc * a + dc as f32 * inv).round().clamp(0.0, 255.0) as u32;
        *p = ((out_a * 255.0).round().clamp(0.0, 255.0) as u32) << 24
            | m((d >> 16) & 255, src[2]) << 16
            | m((d >> 8) & 255, src[1]) << 8
            | m(d & 255, src[0]);
    }
}

pub(crate) unsafe fn fill(dc: HDC, x: f32, y: f32, w: f32, h: f32, radius: f32, c: u32, a: f32) -> bool {
    let (fdc, bits, fw, fh) = FRAME.get();
    if fdc != dc as isize || bits.is_null() {
        return false;
    }
    if w <= 0.0 || h <= 0.0 || a <= 0.003 {
        return true;
    }
    unsafe { GdiFlush() };
    let px = unsafe { std::slice::from_raw_parts_mut(bits, (fw * fh) as usize) };
    let (x0, y0, x1, y1) = (x, y, x + w, y + h);
    let r = radius.min(w / 2.0).min(h / 2.0).max(0.0);
    let src = [(c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32];
    let (ya, yb) = ((y0.floor() as i32).max(0), (y1.ceil() as i32).min(fh));
    let (xa, xb) = ((x0.floor() as i32).max(0), (x1.ceil() as i32).min(fw));
    if xa >= xb {
        return true;
    }
    for yy in ya..yb {
        let py = yy as f32 + 0.5;
        let cv = ((py + 0.5).min(y1) - (py - 0.5).max(y0)).clamp(0.0, 1.0) * a;
        let dy = if py < y0 + r { y0 + r - py } else if py > y1 - r { py - (y1 - r) } else { 0.0 };
        let row = &mut px[(yy * fw) as usize..((yy + 1) * fw) as usize];
        if dy <= 0.0 || r < 0.5 {
            if cv >= 0.996 {
                row[xa as usize..xb as usize].fill(0xFF00_0000 | (src[2] as u32) << 16 | (src[1] as u32) << 8 | src[0] as u32);
            } else {
                row[xa as usize..xb as usize].iter_mut().for_each(|p| blend_px(p, src, cv));
            }
            continue;
        }
        let la = ((x0 + r).ceil() as i32).clamp(xa, xb);
        let rb = ((x1 - r).floor() as i32).clamp(la, xb);
        for xx in xa..la {
            let dx = x0 + r - (xx as f32 + 0.5);
            let cov = (0.5 - ((dx * dx + dy * dy).sqrt() - r)).clamp(0.0, 1.0) * cv;
            blend_px(&mut row[xx as usize], src, cov);
        }
        if cv >= 0.996 {
            row[la as usize..rb as usize].fill(0xFF00_0000 | (src[2] as u32) << 16 | (src[1] as u32) << 8 | src[0] as u32);
        } else {
            row[la as usize..rb as usize].iter_mut().for_each(|p| blend_px(p, src, cv));
        }
        for xx in rb..xb {
            let dx = (xx as f32 + 0.5) - (x1 - r);
            let cov = (0.5 - ((dx * dx + dy * dy).sqrt() - r)).clamp(0.0, 1.0) * cv;
            blend_px(&mut row[xx as usize], src, cov);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frosted_surface_cuts_corners_and_draws_translucent_rim() {
        let (baked, spans) = bake_frosted(64, 32, 12, Mat::Bar, 35, false);
        assert_eq!(baked[0] >> 24, 0, "top-left corner pixel must be transparent");
        let mid_a = baked[16 * 64 + 32] >> 24;
        assert!(mid_a >= 210 && mid_a <= 246, "center alpha should be crisp frosted glass, got {mid_a}");
        let (panel, _) = bake_frosted(64, 32, 12, Mat::Panel, 35, false);
        let panel_a = panel[16 * 64 + 32] >> 24;
        assert!(panel_a >= 240, "Start Menu panel alpha must block background bleed, got {panel_a}");
        assert!(spans[0].0 > 0, "corner row span should be inset");
        assert!(!gpu_liquid_enabled(), "WinOS Rust must never enable WGPU liquid glass");
    }
}
