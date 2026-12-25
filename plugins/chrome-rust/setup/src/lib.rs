//! Per-user install helpers for `ChromeRust_Setup.exe`: WebView2 detection, safe zip extraction,
//! Desktop/Start Menu shortcuts, and uninstall registry management.
use std::{
    env,
    ffi::OsStr,
    fs,
    io::{self, Cursor},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
};
use windows::{
    Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoUninitialize, IPersistFile,
    },
    Win32::UI::Shell::{IShellLinkW, ShellLink},
    core::{Interface, PCWSTR},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, RPC_E_CHANGED_MODE},
    System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_DWORD, REG_SZ,
        RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
    },
};

pub const HKCU_UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ChromeRust";
pub const WEBVIEW2_DOWNLOAD_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";
const WV2_CLIENT_KEY_WOW64: &str =
    r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
const WV2_CLIENT_KEY_NATIVE: &str =
    r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
const WV2_CLIENT_KEY_HKCU: &str =
    r"Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

pub fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

pub fn wide_str(s: &str) -> Vec<u16> {
    wide(OsStr::new(s))
}

pub fn default_install_dir() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join(r"Programs\ChromeRust"))
}

pub fn user_data_dir() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("chrome-rust"))
}

pub fn start_menu_dir() -> Option<PathBuf> {
    env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs\Chrome Rust"))
}

pub fn safe_desktop_dir() -> Option<PathBuf> {
    let profile = env::var_os("USERPROFILE").map(PathBuf::from)?;
    let desk = profile.join("Desktop");
    desk.is_dir().then_some(desk)
}

pub fn is_valid_webview2_version(pv: &str) -> bool {
    let t = pv.trim();
    !t.is_empty() && t != "0.0.0.0"
}

fn reg_get_str(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let sk = wide_str(subkey);
    let vn = wide_str(value_name);
    let mut size = 0u32;
    let rc = unsafe {
        RegGetValueW(
            root,
            sk.as_ptr(),
            vn.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut size,
        )
    };
    if rc != 0 || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let rc = unsafe {
        RegGetValueW(
            root,
            sk.as_ptr(),
            vn.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

pub fn detect_webview2_version() -> Option<String> {
    for (root, key) in [
        (HKEY_LOCAL_MACHINE, WV2_CLIENT_KEY_WOW64),
        (HKEY_LOCAL_MACHINE, WV2_CLIENT_KEY_NATIVE),
        (HKEY_CURRENT_USER, WV2_CLIENT_KEY_HKCU),
    ] {
        if let Some(pv) = reg_get_str(root, key, "pv") {
            if is_valid_webview2_version(&pv) {
                return Some(pv);
            }
        }
    }
    None
}

pub fn reg_get_hkcu_str(subkey: &str, value_name: &str) -> Option<String> {
    reg_get_str(HKEY_CURRENT_USER, subkey, value_name)
}

pub fn reg_set_hkcu_str(subkey: &str, value_name: &str, data: &str) -> Result<(), String> {
    let sk = wide_str(subkey);
    let vn = wide_str(value_name);
    let val = wide_str(data);
    let mut hkey: HKEY = ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sk.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_SET_VALUE,
            ptr::null(),
            &mut hkey,
            ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(format!("RegCreateKeyExW({subkey}) thất bại: {rc}"));
    }
    let rc_set = unsafe {
        RegSetValueExW(
            hkey,
            vn.as_ptr(),
            0,
            REG_SZ,
            val.as_ptr() as *const u8,
            (val.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if rc_set != 0 {
        return Err(format!("RegSetValueExW({value_name}) thất bại: {rc_set}"));
    }
    Ok(())
}

pub fn reg_set_hkcu_dword(subkey: &str, value_name: &str, data: u32) -> Result<(), String> {
    let sk = wide_str(subkey);
    let vn = wide_str(value_name);
    let mut hkey: HKEY = ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sk.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_SET_VALUE,
            ptr::null(),
            &mut hkey,
            ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(format!("RegCreateKeyExW({subkey}) thất bại: {rc}"));
    }
    let bytes = data.to_le_bytes();
    let rc_set = unsafe {
        RegSetValueExW(
            hkey,
            vn.as_ptr(),
            0,
            REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        )
    };
    unsafe { RegCloseKey(hkey) };
    if rc_set != 0 {
        return Err(format!("RegSetValueExW({value_name}) thất bại: {rc_set}"));
    }
    Ok(())
}

pub fn reg_delete_hkcu_tree(subkey: &str) -> Result<(), String> {
    let sk = wide_str(subkey);
    let rc = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, sk.as_ptr()) };
    if rc == 0 || rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteTreeW({subkey}) thất bại: {rc}"))
    }
}

pub fn extract_payload_zip(zip_bytes: &[u8], dest_dir: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Không tạo được {}: {e}", dest_dir.display()))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("Gói payload zip không hợp lệ: {e}"))?;
    let mut extracted = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Không đọc được mục #{i}: {e}"))?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err(format!(
                "Từ chối đường dẫn không an toàn trong zip: {:?}",
                entry.name()
            ));
        };
        let out_path = dest_dir.join(&rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Không tạo được {}: {e}", out_path.display()))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Không tạo được {}: {e}", parent.display()))?;
        }
        let mut outfile = fs::File::create(&out_path)
            .map_err(|e| format!("Không ghi được {}: {e}", out_path.display()))?;
        io::copy(&mut entry, &mut outfile)
            .map_err(|e| format!("Lỗi giải nén {}: {e}", out_path.display()))?;
        extracted.push(out_path);
    }
    Ok(extracted)
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init_sta() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if hr.0 == 0 || hr.0 == 1 {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr.0 == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!("CoInitializeEx thất bại: 0x{:08X}", hr.0 as u32))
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

pub fn create_shortcut(
    lnk_path: &Path,
    target_exe: &Path,
    args: &str,
    desc: &str,
) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Không tạo được thư mục shortcut: {e}"))?;
    }
    let _com = ComGuard::init_sta()?;
    let target_w = wide(target_exe.as_os_str());
    let work_dir = target_exe.parent().unwrap_or_else(|| Path::new("."));
    let work_w = wide(work_dir.as_os_str());
    let args_w = wide_str(args);
    let desc_w = wide_str(desc);
    let lnk_w = wide(lnk_path.as_os_str());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("CoCreateInstance(ShellLink) thất bại: {e}"))?;
        link.SetPath(PCWSTR(target_w.as_ptr()))
            .map_err(|e| format!("SetPath thất bại: {e}"))?;
        link.SetWorkingDirectory(PCWSTR(work_w.as_ptr()))
            .map_err(|e| format!("SetWorkingDirectory thất bại: {e}"))?;
        if !args.is_empty() {
            link.SetArguments(PCWSTR(args_w.as_ptr()))
                .map_err(|e| format!("SetArguments thất bại: {e}"))?;
        }
        if !desc.is_empty() {
            link.SetDescription(PCWSTR(desc_w.as_ptr()))
                .map_err(|e| format!("SetDescription thất bại: {e}"))?;
        }
        let persist: IPersistFile = link
            .cast()
            .map_err(|e| format!("QueryInterface(IPersistFile) thất bại: {e}"))?;
        persist
            .Save(PCWSTR(lnk_w.as_ptr()), true)
            .map_err(|e| format!("IPersistFile::Save({}) thất bại: {e}", lnk_path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            for (name, data) in entries {
                w.start_file(*name, opts).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn default_install_dir_is_per_user_chromerust() {
        let dir = default_install_dir().unwrap();
        let s = dir.to_string_lossy().to_ascii_lowercase();
        assert!(s.ends_with(r"\programs\chromerust"), "{s}");
        assert!(!s.contains("program files"), "{s}");
    }

    #[test]
    fn webview2_version_validation() {
        assert!(!is_valid_webview2_version(""));
        assert!(!is_valid_webview2_version("0.0.0.0"));
        assert!(is_valid_webview2_version("159.0.4402.78"));
    }

    #[test]
    fn extract_payload_zip_rejects_zip_slip() {
        let base = env::temp_dir().join(format!("chromerust-zip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let good = make_zip(&[("chrome-rust.exe", b"mz")]);
        assert_eq!(extract_payload_zip(&good, &base).unwrap().len(), 1);
        let evil = make_zip(&[("../evil.exe", b"bad")]);
        assert!(extract_payload_zip(&evil, &base).is_err());
        let _ = fs::remove_dir_all(&base);
    }
}
