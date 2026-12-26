//! Safe UTF-16 file opening via `ShellExecuteExW` (`SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI`),
//! explicit `0x80040900` / missing-association handling with Vietnamese dialog, fallback video player
//! from `config.toml`, and `SHOpenWithDialog`.
use std::{
    ffi::OsStr,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::Path,
    process::Command,
    ptr,
};
use windows::{
    Win32::{
        Foundation::HWND as WHWND,
        UI::Shell::{OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO, SHOpenWithDialog},
    },
    core::PCWSTR,
};
use windows_sys::Win32::{
    Foundation::{GetLastError, HWND, RPC_E_CHANGED_MODE},
    System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    },
    UI::{
        Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::{
            IDNO, IDOK, IDYES, MB_ICONWARNING, MB_OKCANCEL, MB_YESNOCANCEL, MessageBoxW,
            SW_SHOWNORMAL,
        },
    },
};

pub const ERR_APP_NOT_REGISTERED_0X80040900: u32 = 0x8004_0900;
const ERROR_FILE_NOT_FOUND_CODE: u32 = 2;
const ERROR_PATH_NOT_FOUND_CODE: u32 = 3;
const ERROR_SHARING_VIOLATION_CODE: u32 = 32;
const ERROR_NO_ASSOCIATION_CODE: u32 = 1155;
const SE_ERR_ASSOCINCOMPLETE_CODE: usize = 27;
const SE_ERR_NOASSOC_CODE: usize = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenFailureKind {
    AppNotRegistered0x80040900,
    NoAssociation,
    SharingViolation,
    NotFound,
    Other(u32),
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init_sta() -> Result<Self, String> {
        let hr = unsafe {
            CoInitializeEx(
                ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        if hr == 0 || hr == 1 {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!("CoInitializeEx thất bại: 0x{:08X}", hr as u32))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

/// Encodes an OS string into a NUL-terminated UTF-16 buffer (safe for Vietnamese diacritics).
pub(crate) fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

pub fn classify_open_error(win32_err: u32, hinst: usize) -> OpenFailureKind {
    if win32_err == ERR_APP_NOT_REGISTERED_0X80040900
        || hinst as u32 == ERR_APP_NOT_REGISTERED_0X80040900
    {
        OpenFailureKind::AppNotRegistered0x80040900
    } else if win32_err == ERROR_NO_ASSOCIATION_CODE
        || hinst == SE_ERR_NOASSOC_CODE
        || hinst == SE_ERR_ASSOCINCOMPLETE_CODE
    {
        OpenFailureKind::NoAssociation
    } else if win32_err == ERROR_SHARING_VIOLATION_CODE {
        OpenFailureKind::SharingViolation
    } else if win32_err == ERROR_FILE_NOT_FOUND_CODE || win32_err == ERROR_PATH_NOT_FOUND_CODE {
        OpenFailureKind::NotFound
    } else {
        OpenFailureKind::Other(if win32_err != 0 {
            win32_err
        } else {
            hinst as u32
        })
    }
}

pub fn format_vietnamese_error(path: &Path, kind: OpenFailureKind, raw_code: u32) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    match kind {
        OpenFailureKind::AppNotRegistered0x80040900 => format!(
            "Không thể mở \"{name}\" do ứng dụng mặc định của Windows bị lỗi hoặc thiếu đăng ký (mã lỗi 0x80040900)."
        ),
        OpenFailureKind::NoAssociation => format!(
            "Chưa có ứng dụng mặc định cho \"{name}\" (mã lỗi {raw_code} / 0x{raw_code:08X})."
        ),
        OpenFailureKind::SharingViolation => format!(
            "Tệp \"{name}\" đang được tiến trình khác sử dụng/khóa chia sẻ (mã lỗi 32 / ERROR_SHARING_VIOLATION)."
        ),
        OpenFailureKind::NotFound => format!(
            "Không tìm thấy tệp \"{}\" (mã lỗi {raw_code}).",
            path.display()
        ),
        OpenFailureKind::Other(c) => format!(
            "Không thể mở \"{name}\" (mã lỗi {c} / 0x{c:08X})."
        ),
    }
}

#[cfg(test)]
pub(crate) fn should_offer_fallback(kind: OpenFailureKind, is_video: bool) -> bool {
    matches!(
        kind,
        OpenFailureKind::AppNotRegistered0x80040900
            | OpenFailureKind::NoAssociation
            | OpenFailureKind::SharingViolation
    ) || is_video
}

fn open_shell_item_with_hwnd(hwnd: HWND, path: &Path) -> Result<(), (OpenFailureKind, u32, String)> {
    if !path.exists() {
        let msg = format_vietnamese_error(path, OpenFailureKind::NotFound, ERROR_FILE_NOT_FOUND_CODE);
        return Err((OpenFailureKind::NotFound, ERROR_FILE_NOT_FOUND_CODE, msg));
    }
    let _com = ComGuard::init_sta().map_err(|msg| (OpenFailureKind::Other(1), 1, msg))?;

    let verb = to_wide_null(OsStr::new("open"));
    let file_w = to_wide_null(path.as_os_str());
    let parent_w = path.parent().map(|d| to_wide_null(d.as_os_str()));

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI;
    sei.hwnd = hwnd;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file_w.as_ptr();
    sei.lpDirectory = parent_w.as_ref().map_or(ptr::null(), |d| d.as_ptr());
    sei.nShow = SW_SHOWNORMAL;

    let ok = unsafe { ShellExecuteExW(&mut sei) };
    let hinst = sei.hInstApp as isize;
    if ok != 0 && hinst > 32 {
        return Ok(());
    }
    let win32_err = unsafe { GetLastError() };
    let raw = if win32_err != 0 {
        win32_err
    } else {
        hinst.max(0) as u32
    };
    let kind = classify_open_error(win32_err, hinst.max(0) as usize);
    let msg = format_vietnamese_error(path, kind, raw);
    Err((kind, raw, msg))
}

/// Opens a file with its registered Windows handler using strict UTF-16 `ShellExecuteExW`.
#[allow(dead_code)]
pub fn open_shell_item(path: &Path) -> Result<(), String> {
    open_shell_item_with_hwnd(ptr::null_mut(), path).map_err(|(_, _, msg)| msg)
}

pub(crate) unsafe fn show_open_with_dialog(hwnd: HWND, path: &Path) -> Result<(), String> {
    let file_w = to_wide_null(path.as_os_str());
    let info = OPENASINFO {
        pcszFile: PCWSTR(file_w.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
    };
    match unsafe { SHOpenWithDialog(Some(WHWND(hwnd)), &info) } {
        Ok(()) => Ok(()),
        Err(e) => {
            // When Explorer is not the active shell, SHOpenWithDialog can fail; fall back to our own handler list.
            crate::openwith::open_with(hwnd, path);
            Err(format!("SHOpenWithDialog thất bại: 0x{:08X}", e.code().0 as u32))
        }
    }
}

pub(crate) unsafe fn open_shell_item_interactive(hwnd: HWND, path: &Path) {
    let Err((kind, _raw_code, msg)) = open_shell_item_with_hwnd(hwnd, path) else {
        crate::sh::keep_on_screen(crate::sh::top_windows());
        return;
    };
    if matches!(kind, OpenFailureKind::NotFound) {
        let title = to_wide_null(OsStr::new("Không tìm thấy tệp — WinRust Explorer"));
        let body = to_wide_null(OsStr::new(&msg));
        unsafe { MessageBoxW(hwnd, body.as_ptr(), title.as_ptr(), MB_ICONWARNING) };
        return;
    }

    let cfg = winrust_common::config::load_config();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()));
    let is_video = winrust_common::config::is_video_extension(path);
    let fallback = if is_video
        || matches!(
            kind,
            OpenFailureKind::AppNotRegistered0x80040900 | OpenFailureKind::NoAssociation
        ) {
        winrust_common::config::find_fallback_video_player(&cfg, exe_dir.as_deref())
    } else {
        None
    };

    let title = to_wide_null(OsStr::new("Không thể mở tệp — WinRust Explorer"));
    if let Some((player, extra_args)) = fallback {
        let player_name = player
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| player.to_string_lossy().into_owned());
        let text = format!(
            "{msg}\n\nBạn muốn làm gì?\n• Yes (Có): Mở bằng trình phát dự phòng ({player_name})\n• No (Không): Chọn ứng dụng khác (Open With)\n• Cancel (Hủy): Đóng"
        );
        let body = to_wide_null(OsStr::new(&text));
        match unsafe {
            MessageBoxW(
                hwnd,
                body.as_ptr(),
                title.as_ptr(),
                MB_YESNOCANCEL | MB_ICONWARNING,
            )
        } {
            IDYES => {
                let mut cmd = Command::new(&player);
                cmd.args(&extra_args).arg(path);
                if let Err(e) = cmd.spawn() {
                    let err_txt = to_wide_null(OsStr::new(&format!(
                        "Không thể chạy trình phát dự phòng \"{player_name}\": {e}"
                    )));
                    unsafe { MessageBoxW(hwnd, err_txt.as_ptr(), title.as_ptr(), MB_ICONWARNING) };
                }
            }
            IDNO => {
                let _ = unsafe { show_open_with_dialog(hwnd, path) };
            }
            _ => {}
        }
    } else {
        let text = format!(
            "{msg}\n\nBấm OK để mở hộp thoại Chọn ứng dụng khác (Open With), hoặc Cancel để đóng."
        );
        let body = to_wide_null(OsStr::new(&text));
        if unsafe {
            MessageBoxW(
                hwnd,
                body.as_ptr(),
                title.as_ptr(),
                MB_OKCANCEL | MB_ICONWARNING,
            )
        } == IDOK
        {
            let _ = unsafe { show_open_with_dialog(hwnd, path) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_encoding_preserves_vietnamese_diacritics() {
        let sample = Path::new(r"video đã cắt\6.mp4");
        let wide = to_wide_null(sample.as_os_str());
        assert_eq!(wide.last().copied(), Some(0));
        let decoded = String::from_utf16(&wide[..wide.len() - 1]).unwrap();
        assert_eq!(decoded, r"video đã cắt\6.mp4");
    }

    #[test]
    fn nonexistent_path_returns_not_found_error() {
        let missing = Path::new(r"Z:\__winrust_missing__\video đã cắt\6.mp4");
        let err = open_shell_item(missing).unwrap_err();
        assert!(err.contains("Không tìm thấy"), "{err}");
    }

    #[test]
    fn classifies_0x80040900_no_assoc_and_sharing_violation() {
        assert_eq!(
            classify_open_error(ERR_APP_NOT_REGISTERED_0X80040900, 0),
            OpenFailureKind::AppNotRegistered0x80040900
        );
        assert_eq!(
            classify_open_error(0, ERR_APP_NOT_REGISTERED_0X80040900 as usize),
            OpenFailureKind::AppNotRegistered0x80040900
        );
        assert_eq!(
            classify_open_error(ERROR_NO_ASSOCIATION_CODE, 0),
            OpenFailureKind::NoAssociation
        );
        assert_eq!(
            classify_open_error(0, SE_ERR_NOASSOC_CODE),
            OpenFailureKind::NoAssociation
        );
        assert_eq!(
            classify_open_error(ERROR_SHARING_VIOLATION_CODE, 0),
            OpenFailureKind::SharingViolation
        );

        let msg = format_vietnamese_error(
            Path::new(r"video đã cắt\6.mp4"),
            OpenFailureKind::AppNotRegistered0x80040900,
            ERR_APP_NOT_REGISTERED_0X80040900,
        );
        assert!(msg.contains("0x80040900"), "{msg}");
        assert!(msg.contains("6.mp4"), "{msg}");
        assert!(should_offer_fallback(
            OpenFailureKind::AppNotRegistered0x80040900,
            true
        ));
    }
}
