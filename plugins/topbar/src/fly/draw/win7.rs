//! Minimal Win7 layout shims so `fly.rs` compiles without the 524-line Win7 Start renderer.
use super::*;

pub(crate) const WIN7_W: i32 = 420;
pub(crate) const WIN7_MIN_H: i32 = 300;
pub(crate) const WIN7_MAX_H: i32 = 560;
pub(crate) const TOP_MARGIN: i32 = 8;
pub(crate) const ROW_H: i32 = 34;

pub(crate) fn rows_avail(h: i32) -> i32 { (h - TOP_MARGIN * 2).max(0) }
pub(crate) fn max_scroll(h: i32, total: usize) -> i32 {
    (total as i32 * ROW_H - rows_avail(h)).max(0)
}
pub(crate) fn left_row(i: usize, sy: i32) -> RECT {
    let top = TOP_MARGIN + i as i32 * ROW_H - sy;
    RECT { left: 8, top, right: 240, bottom: top + ROW_H }
}
pub(crate) fn row_clip(r: RECT, h: i32) -> Option<RECT> {
    let top = r.top.max(TOP_MARGIN);
    let bottom = r.bottom.min(h - TOP_MARGIN);
    (bottom > top).then_some(RECT { top, bottom, ..r })
}
pub(crate) fn link_count(h: i32, n: usize) -> usize { n.min((rows_avail(h) / 30).max(0) as usize) }
pub(crate) fn tool_rect(i: usize) -> RECT {
    let top = 8 + i as i32 * 32;
    RECT { left: 8, top, right: 210, bottom: top + 30 }
}
pub(crate) fn keyboard_rect(h: i32) -> RECT {
    RECT { left: 8, top: h - 38, right: 40, bottom: h - 8 }
}
pub(crate) fn link_rect(j: usize, w: i32) -> RECT {
    let top = 12 + j as i32 * 30;
    RECT { left: w - 160, top, right: w - 8, bottom: top + 28 }
}
pub(crate) fn confirm_rects(w: i32, h: i32) -> (RECT, RECT) {
    (
        RECT { left: w / 2 - 110, top: h - 44, right: w / 2 - 6, bottom: h - 10 },
        RECT { left: w / 2 + 6, top: h - 44, right: w / 2 + 110, bottom: h - 10 },
    )
}
pub(crate) fn shutdown_main_rect(w: i32, h: i32) -> RECT {
    RECT { left: w - 130, top: h - 38, right: w - 34, bottom: h - 8 }
}
pub(crate) fn shutdown_arrow_rect(w: i32, h: i32) -> RECT {
    RECT { left: w - 34, top: h - 38, right: w - 8, bottom: h - 8 }
}
pub(crate) fn power_menu_rows(_w: i32, h: i32, n: usize) -> usize {
    n.min(((h - 48) / 30).max(0) as usize)
}
pub(crate) fn power_menu_rect(w: i32, h: i32, n: usize) -> RECT {
    let mh = n as i32 * 30 + 8;
    RECT { left: w - 160, top: (h - 44 - mh).max(8), right: w - 8, bottom: h - 44 }
}
pub(crate) fn power_menu_row(menu: RECT, i: usize) -> RECT {
    let top = menu.top + 4 + i as i32 * 30;
    RECT { left: menu.left + 4, top, right: menu.right - 4, bottom: top + 28 }
}
pub(crate) fn tools_size() -> (i32, i32) { (220, 200) }
pub(crate) unsafe fn paint_tools(_dc: HDC, _w: i32, _h: i32, _f_glyph: HFONT) {}
pub(crate) unsafe fn paint_start_win7(dc: HDC, k: Kind, w: i32, h: i32, f_txt: HFONT, f_small: HFONT, f_glyph: HFONT, f_semi: HFONT, f_title: HFONT) {
    unsafe { crate::fly::draw::pages::paint_start(dc, k, w, h, f_txt, f_small, f_glyph, f_semi, f_title, f_small) };
}
