//! Safe Explorer item selection using `ILCreateFromPathW` + `SHOpenFolderAndSelectItems` + `ILFree`.
//! Replaces `explorer.exe /select,...` so Windows never falls back to `OneDrive\Documents`.
use std::{
    ffi::c_void,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
};
use windows_sys::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    },
    UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems},
};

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

struct PidlGuard(*mut c_void);

impl Drop for PidlGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ILFree(self.0 as _) };
        }
    }
}

/// Validates existence and strips `\\?\` extended-length prefixes that `ILCreateFromPathW` rejects.
pub fn normalize_shell_path(path: &Path) -> Result<PathBuf, String> {
    if !path.exists() {
        return Err(format!("Đường dẫn không tồn tại: {}", path.display()));
    }
    let s = path.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        return Ok(PathBuf::from(format!(r"\\{unc}")));
    }
    if let Some(plain) = s.strip_prefix(r"\\?\") {
        return Ok(PathBuf::from(plain));
    }
    Ok(path.to_path_buf())
}

/// Opens the containing folder and selects `path` via Shell PIDL API (never spawns `explorer.exe /select`).
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let clean = normalize_shell_path(path)?;
    let _com = ComGuard::init_sta()?;
    let wide: Vec<u16> = clean.as_os_str().encode_wide().chain([0]).collect();
    let pidl = unsafe { ILCreateFromPathW(wide.as_ptr()) };
    if pidl.is_null() {
        return Err(format!(
            "ILCreateFromPathW không phân giải được: {}",
            clean.display()
        ));
    }
    let _pidl_guard = PidlGuard(pidl as *mut c_void);
    let hr = unsafe { SHOpenFolderAndSelectItems(pidl, 0, ptr::null(), 0) };
    if hr < 0 {
        return Err(format!(
            "SHOpenFolderAndSelectItems thất bại: 0x{:08X}",
            hr as u32
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn nonexistent_path_returns_err() {
        let missing = Path::new(r"Z:\__winrust_missing__\video đã cắt\6.mp4");
        assert!(normalize_shell_path(missing).is_err());
        assert!(reveal_in_explorer(missing).is_err());
    }

    #[test]
    fn normalize_preserves_vietnamese_utf16_and_strips_verbatim_prefix() {
        let base = std::env::temp_dir()
            .join(format!("winrust-rev-{}", std::process::id()))
            .join("video đã cắt");
        let _ = fs::remove_dir_all(base.parent().unwrap());
        fs::create_dir_all(&base).unwrap();
        let file = base.join("6.mp4");
        fs::write(&file, b"demo").unwrap();

        let verbatim = PathBuf::from(format!(r"\\?\{}", file.display()));
        let norm = normalize_shell_path(&verbatim).unwrap();
        assert_eq!(norm, file);
        assert!(norm.to_string_lossy().contains(r"video đã cắt\6.mp4"));

        let _ = fs::remove_dir_all(base.parent().unwrap());
    }
}
