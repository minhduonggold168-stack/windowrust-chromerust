//! Custom chrome trim for rust-explorer's native popup menus.
//!
//! Windows draws its popup frame inside the `#32768` window. On current Windows 11 dark menus that leaves a light rim
//! of three pixels on every side; DWM border attributes are ignored there. Clip the rim with a rounded window region,
//! and reserve the clipped amount as invisible ownerdraw spacer rows at both ends so the visible menu keeps its full
//! original height, padding and row geometry. Only hooks in upstream `menu.rs` call into this module.

use super::*;

/// Pixels trimmed from every side of a popup. Two DIP covers thicker frames at high DPI; never fewer than the three
/// physical pixels measured on Windows 11 26H2 at 200%.
pub(super) fn frame_inset() -> i32 { sc(2).max(3) }

/// Recognises the invisible spacer rows created here. Original `Entry` has no custom padding flag: an empty, disabled,
/// glyph-less owner-draw row that is not a separator, submenu or Shell conversion is ours. No user-visible row matches.
pub(super) fn is_pad(e: &Entry) -> bool {
    e.off && !e.sep && !e.sub && !e.shell && e.glyph.is_empty() && e.msaa_len == 0 && e.bitmap.is_null() && e.label.as_slice() == [0]
}

/// Height of one spacer row reported to the native menu layout through `WM_MEASUREITEM`.
pub(super) fn pad_height() -> u32 { frame_inset() as u32 }

unsafe fn insert_pad(m: HMENU, pos: u32) {
    let mut e = Box::new(Entry {
        msaa_sig: 0xAA0D_F00D, msaa_len: 0, msaa_text: ptr::null(), label: vec![0u16; 1],
        glyph: "", checked: false, shell: false, default: false, bitmap: ptr::null_mut(), checkmarks: [ptr::null_mut(); 2],
        sep: false, sub: false, off: true,
    });
    e.msaa_text = e.label.as_ptr();
    let mut mi: MENUITEMINFOW = std::mem::zeroed();
    mi.cbSize = size_of::<MENUITEMINFOW>() as u32;
    mi.fMask = MIIM_FTYPE | MIIM_ID | MIIM_DATA | MIIM_STATE;
    mi.fType = MFT_OWNERDRAW;
    mi.fState = MFS_DISABLED;
    mi.wID = 0;
    mi.dwItemData = &*e as *const Entry as usize;
    InsertMenuItemW(m, pos, 1, &mi);
    ITEMS.with_borrow_mut(|v| v.push(e));
}

/// Wraps every popup (and each of its existing submenus) in a clipped-away spacer row at top and bottom. The system
/// draws its frame inside the window rect; enlarging the menu by the pixels the region cuts leaves the full original
/// height and rows visible. Idempotent: a menu is padded only once.
unsafe fn pad_menu(m: HMENU) {
    if m.is_null() { return; }
    let count = GetMenuItemCount(m);
    if count < 0 { return; }
    for pos in 0..count as u32 {
        let sub = GetSubMenu(m, pos as i32);
        if !sub.is_null() { pad_menu(sub); }
    }
    if count > 0 {
        let mut mi: MENUITEMINFOW = std::mem::zeroed();
        mi.cbSize = size_of::<MENUITEMINFOW>() as u32;
        mi.fMask = MIIM_DATA;
        if GetMenuItemInfoW(m, 0, 1, &mut mi) != 0 && ours(ODT_MENU, mi.dwItemData).is_some_and(is_pad) { return; }
    }
    insert_pad(m, 0);
    insert_pad(m, GetMenuItemCount(m).max(0) as u32);
}

/// Called before a menu is shown: reserves the pixels `trim` removes. Works for our own and themed Shell menus.
pub(super) unsafe fn prepare(m: HMENU) { pad_menu(m); }

/// Called after a popup has its final window size: trims the native light frame and rounds its corners.
pub(super) unsafe fn trim(hwnd: HWND, w: i32, h: i32) {
    let inset = frame_inset();
    let d = sc(16); // the rounded corner diameter Windows 11 gives its menus
    let rgn = CreateRoundRectRgn(inset, inset, w - inset, h - inset, d, d);
    if !rgn.is_null() { SetWindowRgn(hwnd, rgn, TRUE); } // the window owns the region on success, so it is not deleted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_pixel_padding_wraps_each_menu_and_submenu_once() {
        unsafe {
            crate::ui::set_dpi(192);
            let m = CreatePopupMenu();
            let sub = CreatePopupMenu();
            item(m, 7, "", "Paste", false);
            sep(m);
            item(m, 8, "", "Refresh", false);
            submenu(m, "", "More", sub);
            item(sub, 9, "", "Icons", false);
            sep(sub);
            item(sub, 10, "", "List", false);
            pad_menu(m);
            pad_menu(m); // tracking must not stack a second pair of spacers
            assert_eq!(GetMenuItemCount(m), 6);
            assert_eq!(GetMenuItemCount(sub), 5);
            for menu in [m, sub] {
                for pos in [0, GetMenuItemCount(menu) - 1] {
                    let mut mi: MENUITEMINFOW = std::mem::zeroed();
                    mi.cbSize = size_of::<MENUITEMINFOW>() as u32;
                    mi.fMask = MIIM_FTYPE | MIIM_STATE | MIIM_DATA;
                    assert_ne!(GetMenuItemInfoW(menu, pos as u32, 1, &mut mi), 0);
                    assert_eq!(mi.fType, MFT_OWNERDRAW);
                    assert_ne!(mi.fState & MFS_DISABLED, 0);
                    let e = ours(ODT_MENU, mi.dwItemData).unwrap();
                    assert!(is_pad(e) && e.off && !e.sep);
                    let mut measure: MEASUREITEMSTRUCT = std::mem::zeroed();
                    measure.CtlType = ODT_MENU;
                    measure.itemData = mi.dwItemData;
                    assert!(message(ptr::null_mut(), WM_MEASUREITEM, &mut measure as *mut _ as LPARAM));
                    assert_eq!(measure.itemHeight, pad_height());
                }
            }
            // real rows and commands keep their order and IDs behind the leading spacer
            assert_eq!(GetMenuItemID(m, 1), 7);
            assert_eq!(GetMenuItemID(m, 3), 8);
            assert_eq!(GetSubMenu(m, 4), sub);
            assert_eq!(GetMenuItemID(sub, 1), 9);
            assert_eq!(GetMenuItemID(sub, 3), 10);
            DestroyMenu(m);
            ITEMS.with_borrow_mut(Vec::clear);
        }
    }
}
