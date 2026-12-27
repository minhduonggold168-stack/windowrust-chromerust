//! Shared per-user install, safe zip extraction, shortcut creation, and Explorer rollback helpers.
use std::{
    env,
    ffi::OsStr,
    fs,
    io::{self, Cursor},
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    ptr,
};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
        },
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{Interface, PCWSTR},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, INVALID_HANDLE_VALUE, RPC_E_CHANGED_MODE},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ,
            RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegGetValueW,
            RegOpenKeyExW, RegSetValueExW,
        },
    },
};

pub const HKCU_WINLOGON: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
pub const HKCU_RS_SHELL: &str = r"Software\rs-shell";
pub const HKCU_UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\WinRust";
const HKCU_FOLDER_VERBS: [&str; 3] = [
    r"Software\Classes\Directory\shell\open",
    r"Software\Classes\Folder\shell\open",
    r"Software\Classes\Drive\shell\open",
];

pub fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

pub fn wide_str(s: &str) -> Vec<u16> {
    wide(OsStr::new(s))
}

pub fn default_install_dir() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join(r"Programs\WinRust"))
}

pub fn start_menu_dir() -> Option<PathBuf> {
    env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs\WinRust"))
}

pub fn reg_get_hkcu_str(subkey: &str, value_name: &str) -> Option<String> {
    let sk = wide_str(subkey);
    let vn = wide_str(value_name);
    let mut size = 0u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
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
            HKEY_CURRENT_USER,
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
        return Err(format!("RegSetValueExW({subkey}\\{value_name}) thất bại: {rc_set}"));
    }
    Ok(())
}

pub fn reg_set_hkcu_dword(subkey: &str, value_name: &str, data: u32) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::REG_DWORD;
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
        return Err(format!("RegSetValueExW({subkey}\\{value_name}) thất bại: {rc_set}"));
    }
    Ok(())
}

pub fn reg_delete_hkcu_value(subkey: &str, value_name: &str) -> Result<(), String> {
    let sk = wide_str(subkey);
    let vn = wide_str(value_name);
    let mut hkey: HKEY = ptr::null_mut();
    let rc = unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, sk.as_ptr(), 0, KEY_QUERY_VALUE | KEY_SET_VALUE, &mut hkey)
    };
    if rc == ERROR_FILE_NOT_FOUND || rc == ERROR_PATH_NOT_FOUND {
        return Ok(());
    }
    if rc != 0 {
        return Err(format!("RegOpenKeyExW({subkey}) thất bại: {rc}"));
    }
    let del = unsafe { RegDeleteValueW(hkey, vn.as_ptr()) };
    unsafe { RegCloseKey(hkey) };
    if del == 0 || del == ERROR_FILE_NOT_FOUND || del == ERROR_PATH_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteValueW({subkey}\\{value_name}) thất bại: {del}"))
    }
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

pub fn current_winlogon_shell() -> Option<String> {
    reg_get_hkcu_str(HKCU_WINLOGON, "Shell")
}

pub fn is_explorer_running() -> bool {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return false;
    }
    let mut pe: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut found = false;
    if unsafe { Process32FirstW(snap, &mut pe) } != 0 {
        loop {
            let len = pe
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(pe.szExeFile.len());
            let name = String::from_utf16_lossy(&pe.szExeFile[..len]);
            if name.eq_ignore_ascii_case("explorer.exe") {
                found = true;
                break;
            }
            if unsafe { Process32NextW(snap, &mut pe) } == 0 {
                break;
            }
        }
    }
    unsafe { CloseHandle(snap) };
    found
}

/// Restores Windows default `explorer.exe` shell and removes WinRust HKCU folder overrides only.
pub fn restore_default_explorer() -> Result<String, String> {
    reg_delete_hkcu_value(HKCU_WINLOGON, "Shell")?;
    reg_delete_hkcu_value(HKCU_RS_SHELL, "ReplaceExplorer")?;
    for verb_key in HKCU_FOLDER_VERBS {
        let cmd_key = format!(r"{verb_key}\command");
        if let Some(cmd) = reg_get_hkcu_str(&cmd_key, "") {
            if cmd.to_ascii_lowercase().contains("rust-explorer.exe") {
                let _ = reg_delete_hkcu_tree(verb_key);
            }
        }
    }
    if !is_explorer_running() {
        let win_dir = env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into());
        let explorer = PathBuf::from(win_dir).join("explorer.exe");
        let _ = Command::new(explorer).spawn();
        return Ok(
            "Đã khôi phục cấu hình Shell mặc định và khởi động lại Windows Explorer.".to_string(),
        );
    }
    Ok("Đã khôi phục cấu hình Windows Explorer mặc định (explorer.exe đang chạy).".to_string())
}

/// Explicit manual opt-in ONLY. Never invoked during setup install.
pub fn set_opt_in_shell(rs_shell_exe: &Path) -> Result<(), String> {
    if !rs_shell_exe.is_file() {
        return Err(format!(
            "Không tìm thấy tệp shell: {}",
            rs_shell_exe.display()
        ));
    }
    let val = rs_shell_exe.to_string_lossy().into_owned();
    reg_set_hkcu_str(HKCU_WINLOGON, "Shell", &val)
}

/// Extracts an embedded zip archive into `dest_dir`, rejecting path traversal (zip-slip) entries.
pub fn extract_payload_zip(zip_bytes: &[u8], dest_dir: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Không thể tạo thư mục {}: {e}", dest_dir.display()))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("Gói payload zip không hợp lệ: {e}"))?;
    let mut extracted = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Không đọc được mục #{i} trong zip: {e}"))?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            return Err(format!(
                "Từ chối đường dẫn không an toàn trong zip: {:?}",
                entry.name()
            ));
        };
        let out_path = dest_dir.join(&rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Không tạo được thư mục {}: {e}", out_path.display()))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Không tạo được thư mục {}: {e}", parent.display()))?;
        }
        let mut outfile = fs::File::create(&out_path)
            .map_err(|e| format!("Không ghi được tệp {}: {e}", out_path.display()))?;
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
        let hr = unsafe {
            CoInitializeEx(
                None,
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            )
        };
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

/// Creates a `.lnk` shortcut via native COM `IShellLinkW` + `IPersistFile` (zero PowerShell).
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
    fn default_install_dir_is_per_user_under_localappdata() {
        let dir = default_install_dir().unwrap();
        let s = dir.to_string_lossy().to_ascii_lowercase();
        assert!(s.ends_with(r"\programs\winrust"), "{s}");
        assert!(!s.contains("program files"), "must be per-user: {s}");
    }

    #[test]
    fn extract_payload_zip_succeeds_and_blocks_zip_slip() {
        let base = env::temp_dir().join(format!("winrust-zip-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let good = make_zip(&[
            ("app.exe", b"mz"),
            ("sub/README_CHIA_SE.txt", b"hello"),
        ]);
        let files = extract_payload_zip(&good, &base).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(fs::read(base.join("app.exe")).unwrap(), b"mz");
        assert_eq!(
            fs::read(base.join("sub").join("README_CHIA_SE.txt")).unwrap(),
            b"hello"
        );

        let evil = make_zip(&[("../evil.exe", b"bad")]);
        assert!(extract_payload_zip(&evil, &base).is_err());
        assert!(!base.parent().unwrap().join("evil.exe").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn setup_helpers_never_write_winlogon_shell_during_extract() {
        let src = include_str!("bin/winrust_setup.rs");
        assert!(
            !src.contains("set_opt_in_shell"),
            "installer must never call set_opt_in_shell"
        );
        assert!(
            src.contains("restore_default_explorer"),
            "uninstaller must call restore_default_explorer"
        );
    }

    #[test]
    fn launcher_gates_winos_ui_buttons_behind_opt_in_feature() {
        let src = include_str!("bin/winrust_launcher.rs");
        assert!(src.contains(r#"#[cfg(feature = "winos-ui")]"#));
        assert!(src.contains("ID_OXID_SETTINGS"));
        assert!(src.contains("ID_TOPBAR"));
        assert!(src.contains("oxid-settings.exe"));
        assert!(src.contains("topbar.exe"));

        let lines: Vec<&str> = src.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if line.contains("ID_OXID_SETTINGS") || line.contains("ID_TOPBAR") {
                let start = i.saturating_sub(4);
                let guarded = lines[start..i]
                    .iter()
                    .any(|prev| prev.contains(r#"#[cfg(feature = "winos-ui")]"#));
                assert!(guarded, "line {} is not guarded by winos-ui: {}", i + 1, line);
            }
        }
    }
}
