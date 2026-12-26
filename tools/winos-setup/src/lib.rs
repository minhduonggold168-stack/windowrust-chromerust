//! Shared WinOS Rust Admin install helpers, Session-0-safe process management, ACL,
//! scheduled tasks (`\WinOS_Topbar`, `\WinOS_TaskMgr`), IFEO backup/restore, HKCU-only shell backup/restore.
use std::{
    env,
    ffi::OsStr,
    fs,
    mem::size_of,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        ACL,
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
            SetNamedSecurityInfoW,
        },
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_ELEVATION, TOKEN_QUERY,
        TokenElevation,
    },
    Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE,
            KEY_WOW64_64KEY, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
            RegDeleteTreeW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
        },
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
            PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
        },
    },
    UI::{
        Shell::{SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::{FindWindowW, SW_SHOW, SW_SHOWNORMAL, ShowWindow},
    },
};

pub const APP_VERSION: &str = "1.0.0";
pub const HKLM_UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WinOSRust";
pub const HKCU_WINOS: &str = r"Software\WinOSRust";
pub const HKCU_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const HKCU_WINLOGON: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
pub const IFEO_TASKMGR_KEY: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";
pub const HKLM_WINOS_BACKUP: &str = r"SOFTWARE\WinOSRust\Backup";

const RUN_VALUE_NAMES: [&str; 4] = [
    "WinOSShortcuts",
    "WinOSLauncher",
    "WinOSTopbar",
    "WinOSShell",
];

const WINOS_TASKS: [&str; 2] = [r"\WinOS_Topbar", r"\WinOS_TaskMgr"];

const HKCU_FOLDER_VERBS: [&str; 3] = [
    r"Software\Classes\Directory\shell\open",
    r"Software\Classes\Folder\shell\open",
    r"Software\Classes\Drive\shell\open",
];

const WINOS_PROCESS_ALLOWLIST: [&str; 7] = [
    "rs-shell.exe",
    "topbar.exe",
    "rust-explorer.exe",
    "rtaskmgr-win32.exe",
    "rust-shortcuts.exe",
    "winos-launcher.exe",
    "chrome-rust.exe",
];

const CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;

pub fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn wide_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn default_machine_install_dir() -> PathBuf {
    PathBuf::from(winrust_common::launch::program_files_dir()).join("WinOS Rust")
}

pub fn all_users_start_menu_dir() -> PathBuf {
    PathBuf::from(winrust_common::launch::program_data_dir())
        .join(r"Microsoft\Windows\Start Menu\Programs\WinOS Rust")
}

pub fn public_desktop_dir() -> Option<PathBuf> {
    env::var_os("PUBLIC").map(|p| PathBuf::from(p).join("Desktop"))
}

pub fn is_safe_uninstall_dir(dir: &Path) -> bool {
    let lower = dir.to_string_lossy().to_ascii_lowercase();
    lower.ends_with(r"\winos rust") || lower.ends_with(r"\winosrust")
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut tok = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            tok,
            TokenElevation,
            &mut elev as *mut _ as _,
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(tok);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

pub fn ensure_elevated_or_relaunch() -> Result<bool, String> {
    if is_elevated() {
        return Ok(true);
    }
    let exe = env::current_exe().map_err(|e| format!("Không xác định được exe: {e}"))?;
    let args: Vec<String> = env::args()
        .skip(1)
        .map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a })
        .collect();
    let verb = wide_str("runas");
    let file = wide(exe.as_os_str());
    let params = wide_str(&args.join(" "));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: if args.is_empty() { ptr::null() } else { params.as_ptr() },
        nShow: SW_SHOWNORMAL,
        ..unsafe { std::mem::zeroed() }
    };
    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok == 0 {
        Err("Yêu cầu quyền Administrator để thực hiện thao tác này.".to_string())
    } else {
        Ok(false)
    }
}

pub fn reg_get_str(root: HKEY, subkey: &str, name: &str) -> Option<String> {
    let sk = wide_str(subkey);
    let nm = wide_str(name);
    let mut size = 0u32;
    let flags = RRF_RT_REG_SZ;
    let st = unsafe { RegGetValueW(root, sk.as_ptr(), nm.as_ptr(), flags, ptr::null_mut(), ptr::null_mut(), &mut size) };
    if st != 0 || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize + 1) / 2];
    let st2 = unsafe { RegGetValueW(root, sk.as_ptr(), nm.as_ptr(), flags, ptr::null_mut(), buf.as_mut_ptr() as _, &mut size) };
    if st2 != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

pub fn reg_set_str(root: HKEY, subkey: &str, name: &str, value: &str) -> Result<(), String> {
    let sk = wide_str(subkey);
    let nm = wide_str(name);
    let val = wide_str(value);
    let mut hk = ptr::null_mut();
    let st = unsafe {
        RegCreateKeyExW(
            root,
            sk.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            ptr::null(),
            &mut hk,
            ptr::null_mut(),
        )
    };
    if st != 0 {
        return Err(format!("RegCreateKeyExW({subkey}) thất bại: {st}"));
    }
    let res = unsafe {
        RegSetValueExW(
            hk,
            nm.as_ptr(),
            0,
            REG_SZ,
            val.as_ptr() as _,
            (val.len() * 2) as u32,
        )
    };
    unsafe { RegCloseKey(hk) };
    if res != 0 {
        Err(format!("RegSetValueExW({subkey}\\{name}) thất bại: {res}"))
    } else {
        Ok(())
    }
}

pub fn reg_set_dword(root: HKEY, subkey: &str, name: &str, value: u32) -> Result<(), String> {
    let sk = wide_str(subkey);
    let nm = wide_str(name);
    let mut hk = ptr::null_mut();
    let st = unsafe {
        RegCreateKeyExW(
            root,
            sk.as_ptr(),
            0,
            ptr::null(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            ptr::null(),
            &mut hk,
            ptr::null_mut(),
        )
    };
    if st != 0 {
        return Err(format!("RegCreateKeyExW({subkey}) thất bại: {st}"));
    }
    let bytes = value.to_le_bytes();
    let res = unsafe { RegSetValueExW(hk, nm.as_ptr(), 0, REG_DWORD, bytes.as_ptr(), 4) };
    unsafe { RegCloseKey(hk) };
    if res != 0 {
        Err(format!("RegSetValueExW({subkey}\\{name}) thất bại: {res}"))
    } else {
        Ok(())
    }
}

pub fn reg_delete_value(root: HKEY, subkey: &str, name: &str) -> Result<(), String> {
    let sk = wide_str(subkey);
    let nm = wide_str(name);
    let mut hk = ptr::null_mut();
    let st = unsafe { RegOpenKeyExW(root, sk.as_ptr(), 0, KEY_SET_VALUE | KEY_WOW64_64KEY, &mut hk) };
    if st == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if st != 0 {
        return Err(format!("RegOpenKeyExW({subkey}) thất bại: {st}"));
    }
    let res = unsafe { RegDeleteValueW(hk, nm.as_ptr()) };
    unsafe { RegCloseKey(hk) };
    if res == 0 || res == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteValueW({subkey}\\{name}) thất bại: {res}"))
    }
}

pub fn reg_delete_hkcu_value(subkey: &str, name: &str) -> Result<(), String> {
    reg_delete_value(HKEY_CURRENT_USER, subkey, name)
}

pub fn reg_delete_tree(root: HKEY, subkey: &str) -> Result<(), String> {
    let sk = wide_str(subkey);
    let res = unsafe { RegDeleteTreeW(root, sk.as_ptr()) };
    if res == 0 || res == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteTreeW({subkey}) thất bại: {res}"))
    }
}

pub fn current_winlogon_shell() -> Option<String> {
    reg_get_str(HKEY_CURRENT_USER, HKCU_WINLOGON, "Shell")
}

pub fn shell_backup_path() -> Option<PathBuf> {
    env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"WinOSRust\shell_backup.txt"))
}

fn is_winos_shell(val: &str) -> bool {
    let low = val.trim().to_ascii_lowercase();
    low.contains("rs-shell") || low.contains("winos")
}

pub fn set_opt_in_shell_with_backup(rs_shell: &Path) -> Result<(), String> {
    if !rs_shell.is_file() {
        return Err(format!("Không tìm thấy rs-shell.exe tại {}", rs_shell.display()));
    }
    if let Some(backup) = shell_backup_path() {
        if !backup.exists() {
            if let Some(parent) = backup.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let prev = current_winlogon_shell()
                .filter(|v| !v.trim().is_empty() && !is_winos_shell(v))
                .unwrap_or_else(|| "explorer.exe".to_string());
            let _ = fs::write(&backup, prev.trim());
        }
    }
    reg_set_str(HKEY_CURRENT_USER, HKCU_WINLOGON, "Shell", &rs_shell.to_string_lossy())
}

pub fn should_stop_pid(pid: u32, me_pid: u32, my_session: Option<u32>, target_session: Option<u32>) -> bool {
    if pid == 0 || pid == me_pid {
        return false;
    }
    match (my_session, target_session) {
        (_, Some(0)) => false, // NEVER kill Session 0 services (e.g. rs.exe)
        (Some(me), Some(t)) => me == t,
        _ => false,
    }
}

fn session_of(pid: u32) -> Option<u32> {
    let mut s = 0u32;
    (unsafe { ProcessIdToSessionId(pid, &mut s) } != 0).then_some(s)
}

pub fn stop_winos_processes(me_pid: u32) -> usize {
    let my_session = session_of(unsafe { GetCurrentProcessId() });
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return 0;
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    let mut killed = 0usize;
    unsafe {
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                if WINOS_PROCESS_ALLOWLIST.contains(&name.as_str())
                    && should_stop_pid(entry.th32ProcessID, me_pid, my_session, session_of(entry.th32ProcessID))
                {
                    let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, entry.th32ProcessID);
                    if !h.is_null() {
                        if TerminateProcess(h, 0) != 0 {
                            let _ = WaitForSingleObject(h, 1500);
                            killed += 1;
                        }
                        CloseHandle(h);
                    }
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    killed
}

pub fn restore_default_explorer_with_backup() -> Result<String, String> {
    stop_winos_processes(std::process::id());
    for v in RUN_VALUE_NAMES {
        let _ = reg_delete_value(HKEY_CURRENT_USER, HKCU_RUN, v);
    }
    delete_winos_scheduled_tasks();
    let _ = restore_ifeo_taskmgr();
    if let Some(cur) = current_winlogon_shell() {
        if is_winos_shell(&cur) {
            let restore = shell_backup_path()
                .and_then(|p| fs::read_to_string(p).ok())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !is_winos_shell(s) && !s.eq_ignore_ascii_case("explorer.exe"));
            match restore {
                Some(prev) => reg_set_str(HKEY_CURRENT_USER, HKCU_WINLOGON, "Shell", &prev)?,
                None => reg_delete_value(HKEY_CURRENT_USER, HKCU_WINLOGON, "Shell")?,
            }
        }
    }
    if let Some(b) = shell_backup_path() {
        let _ = fs::remove_file(b);
    }
    unsafe {
        let tray = FindWindowW(wide_str("Shell_TrayWnd").as_ptr(), ptr::null());
        if !tray.is_null() {
            ShowWindow(tray, SW_SHOW);
        }
    }
    let _ = winrust_common::proc::start_shell_explorer();
    Ok("Đã khôi phục Windows Explorer mặc định, dừng WinOS Rust và bật lại taskbar.".to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IfeoRestoreAction {
    LeaveUntouched,
    DeleteValue,
    RestoreValue(String),
}

pub fn decide_ifeo_backup(existing_debugger: Option<&str>, has_backup: bool) -> Option<String> {
    if has_backup {
        return None;
    }
    let cur = existing_debugger.map(str::trim).filter(|s| !s.is_empty())?;
    if cur.to_ascii_lowercase().contains("rtaskmgr") {
        None
    } else {
        Some(cur.to_string())
    }
}

pub fn decide_ifeo_restore(current_debugger: Option<&str>, backup_debugger: Option<&str>) -> IfeoRestoreAction {
    let Some(c) = current_debugger.map(str::trim).filter(|s| !s.is_empty()) else {
        return IfeoRestoreAction::LeaveUntouched;
    };
    let low = c.to_ascii_lowercase();
    if !low.contains("winos rust") && !low.contains("rtaskmgr") {
        return IfeoRestoreAction::LeaveUntouched;
    }
    match backup_debugger.map(str::trim).filter(|s| !s.is_empty()) {
        Some(prev) if !prev.to_ascii_lowercase().contains("rtaskmgr") => IfeoRestoreAction::RestoreValue(prev.to_string()),
        _ => IfeoRestoreAction::DeleteValue,
    }
}

pub fn configure_ifeo_taskmgr(rtaskmgr_exe: &Path) -> Result<(), String> {
    let existing = reg_get_str(HKEY_LOCAL_MACHINE, IFEO_TASKMGR_KEY, "Debugger");
    let has_backup = reg_get_str(HKEY_LOCAL_MACHINE, HKLM_WINOS_BACKUP, "TaskMgrDebugger").is_some();
    if let Some(save) = decide_ifeo_backup(existing.as_deref(), has_backup) {
        reg_set_str(HKEY_LOCAL_MACHINE, HKLM_WINOS_BACKUP, "TaskMgrDebugger", &save)?;
    }
    let cmd = format!("\"{}\"", rtaskmgr_exe.display());
    reg_set_str(HKEY_LOCAL_MACHINE, IFEO_TASKMGR_KEY, "Debugger", &cmd)
}

pub fn restore_ifeo_taskmgr() -> Result<(), String> {
    let current = reg_get_str(HKEY_LOCAL_MACHINE, IFEO_TASKMGR_KEY, "Debugger");
    let backup = reg_get_str(HKEY_LOCAL_MACHINE, HKLM_WINOS_BACKUP, "TaskMgrDebugger");
    match decide_ifeo_restore(current.as_deref(), backup.as_deref()) {
        IfeoRestoreAction::LeaveUntouched => return Ok(()),
        IfeoRestoreAction::DeleteValue => reg_delete_value(HKEY_LOCAL_MACHINE, IFEO_TASKMGR_KEY, "Debugger")?,
        IfeoRestoreAction::RestoreValue(prev) => reg_set_str(HKEY_LOCAL_MACHINE, IFEO_TASKMGR_KEY, "Debugger", &prev)?,
    }
    let _ = reg_delete_value(HKEY_LOCAL_MACHINE, HKLM_WINOS_BACKUP, "TaskMgrDebugger");
    Ok(())
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn build_scheduled_task_xml(exe: &Path, args: &str, elevated: bool, logon: bool, user_id: &str) -> String {
    let cmd = xml_escape(&exe.to_string_lossy());
    let run_level = if elevated { "HighestAvailable" } else { "LeastPrivilege" };
    let uid = if user_id.trim().is_empty() {
        String::new()
    } else {
        format!("\n      <UserId>{}</UserId>", xml_escape(user_id.trim()))
    };
    let triggers = if logon {
        format!("  <Triggers>\n    <LogonTrigger>\n      <Enabled>true</Enabled>{uid}\n    </LogonTrigger>\n  </Triggers>\n")
    } else {
        "  <Triggers />\n".to_string()
    };
    let args_xml = if args.trim().is_empty() {
        String::new()
    } else {
        format!("\n      <Arguments>{}</Arguments>", xml_escape(args.trim()))
    };
    let work_dir = exe
        .parent()
        .map(|p| format!("\n      <WorkingDirectory>{}</WorkingDirectory>", xml_escape(&p.to_string_lossy())))
        .unwrap_or_default();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n\
{triggers}\
  <Principals>\n\
    <Principal id=\"Author\">{uid}\n\
      <LogonType>InteractiveToken</LogonType>\n\
      <RunLevel>{run_level}</RunLevel>\n\
    </Principal>\n\
  </Principals>\n\
  <Settings>\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\n\
    <AllowHardTerminate>true</AllowHardTerminate>\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\n\
    <Priority>5</Priority>\n\
  </Settings>\n\
  <Actions Context=\"Author\">\n\
    <Exec>\n\
      <Command>{cmd}</Command>{args_xml}{work_dir}\n\
    </Exec>\n\
  </Actions>\n\
</Task>\n"
    )
}

pub fn register_scheduled_task(name: &str, exe: &Path, args: &str, elevated: bool, logon: bool) -> Result<(), String> {
    let user = env::var("USERNAME").unwrap_or_default();
    let user_id = match env::var("USERDOMAIN") {
        Ok(d) if !d.trim().is_empty() && !user.trim().is_empty() => format!("{}\\{}", d.trim(), user.trim()),
        _ => user,
    };
    let xml = build_scheduled_task_xml(exe, args, elevated, logon, &user_id);
    let mut bytes = Vec::with_capacity(2 + xml.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for u in xml.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let tmp = env::temp_dir().join(format!("winos-task-{}-{}.xml", name, std::process::id()));
    fs::write(&tmp, &bytes).map_err(|e| format!("Không ghi được XML {name}: {e}"))?;
    let tn = format!(r"\{name}");
    let out = Command::new("schtasks.exe")
        .args(["/Create", "/F", "/TN", &tn, "/XML", &tmp.to_string_lossy()])
        .creation_flags(CREATE_NO_WINDOW_FLAG)
        .output();
    let _ = fs::remove_file(&tmp);
    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("schtasks /Create {tn} lỗi: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => Err(format!("Không chạy được schtasks.exe: {e}")),
    }
}

pub fn delete_winos_scheduled_tasks() {
    for task in WINOS_TASKS {
        let _ = Command::new("schtasks.exe")
            .args(["/Delete", "/F", "/TN", task])
            .creation_flags(CREATE_NO_WINDOW_FLAG)
            .output();
    }
}

pub fn apply_program_files_acl(dir: &Path) -> Result<(), String> {
    let sddl = wide_str("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;RX;;;BU)");
    let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, ptr::null_mut()) } == 0 {
        return Err("ConvertStringSecurityDescriptorToSecurityDescriptorW thất bại".to_string());
    }
    let mut present = 0;
    let mut defaulted = 0;
    let mut dacl: *mut ACL = ptr::null_mut();
    let ok = unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) };
    if ok != 0 {
        let mut path_w = wide(dir.as_os_str());
        let _ = unsafe {
            SetNamedSecurityInfoW(
                path_w.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                dacl,
                ptr::null(),
            )
        };
    }
    unsafe { LocalFree(sd) };
    Ok(())
}

fn grant_users_write_file(path: &Path) {
    if !path.is_file() {
        return;
    }
    let icacls = PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
        .join(r"System32\icacls.exe");
    let _ = Command::new(icacls)
        .arg(path)
        .args(["/grant", "*S-1-5-32-545:(W)"])
        .creation_flags(CREATE_NO_WINDOW_FLAG)
        .output();
}

pub fn configure_oxid_style_and_dock_defaults() -> Result<(), String> {
    let pd = PathBuf::from(env::var_os("ProgramData").unwrap_or_else(|| r"C:\ProgramData".into()))
        .join("WinOSRust");
    fs::create_dir_all(&pd).map_err(|e| format!("Không tạo được {}: {e}", pd.display()))?;
    let style_file = pd.join("style.txt");
    fs::write(&style_file, "oxid").map_err(|e| format!("Không ghi được style.txt: {e}"))?;
    grant_users_write_file(&style_file);
    let glass_file = pd.join("glass.txt");
    if !glass_file.is_file() {
        let _ = fs::write(&glass_file, "liquid=1\nappearance=1\ntint=35\nclarity=55\n");
    }
    grant_users_write_file(&glass_file);
    if let Some(local) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        let dock_dir = local.join("WinOSRust");
        let _ = fs::create_dir_all(&dock_dir);
        let dock_json = dock_dir.join("dock.json");
        if !dock_json.is_file() {
            let defaults = "{\n  \"magnification_enabled\": true,\n  \"base_icon_size\": 42.0,\n  \"max_scale\": 1.45,\n  \"effect_radius\": 2.30,\n  \"spacing\": 8.0,\n  \"reduced_motion\": false\n}\n";
            let _ = fs::write(&dock_json, defaults);
        }
    }
    Ok(())
}

pub fn configure_hkcu_folder_verbs(rust_explorer_exe: &Path) -> Result<(), String> {
    let cmd = format!("\"{}\" \"%1\"", rust_explorer_exe.display());
    for verb_key in HKCU_FOLDER_VERBS {
        let cmd_key = format!(r"{verb_key}\command");
        reg_set_str(HKEY_CURRENT_USER, &cmd_key, "", &cmd)?;
        reg_set_str(HKEY_CURRENT_USER, &cmd_key, "DelegateExecute", "")?;
    }
    Ok(())
}

pub fn prepare_clean_for_inno(_target_dir: &Path) -> Result<(), String> {
    stop_winos_processes(std::process::id());
    Ok(())
}

pub fn configure_post_install(target_dir: &Path, oxid: bool, mode_az: bool, integrate_tools: bool) -> Result<(), String> {
    let _ = apply_program_files_acl(target_dir);
    if oxid {
        let _ = configure_oxid_style_and_dock_defaults();
    }
    delete_winos_scheduled_tasks();
    if integrate_tools {
        let rtaskmgr = target_dir.join("rtaskmgr-win32.exe");
        if rtaskmgr.is_file() {
            let _ = configure_ifeo_taskmgr(&rtaskmgr);
            let _ = register_scheduled_task("WinOS_TaskMgr", &rtaskmgr, "", true, false);
        }
        let rx = target_dir.join("rust-explorer.exe");
        if rx.is_file() {
            let _ = configure_hkcu_folder_verbs(&rx);
        }
    }
    let topbar = target_dir.join("topbar.exe");
    if topbar.is_file() {
        let args = if mode_az { "" } else { "--keep-taskbar" };
        let _ = register_scheduled_task("WinOS_Topbar", &topbar, args, true, true);
    }
    Ok(())
}

pub fn schedule_delete_on_reboot(path: &Path) {
    let w = wide(path.as_os_str());
    unsafe {
        MoveFileExW(w.as_ptr(), ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_0_guard_ifeo_and_xml_work() {
        assert!(!should_stop_pid(123, 1, Some(1), Some(0)));
        assert!(should_stop_pid(123, 1, Some(1), Some(1)));
        assert!(!should_stop_pid(1, 1, Some(1), Some(1)));
        assert_eq!(decide_ifeo_backup(Some("proc.exe"), false), Some("proc.exe".into()));
        assert_eq!(decide_ifeo_backup(Some(r"C:\Program Files\WinOS Rust\rtaskmgr-win32.exe"), false), None);
        assert_eq!(
            decide_ifeo_restore(Some(r#""C:\Program Files\WinOS Rust\rtaskmgr-win32.exe""#), None),
            IfeoRestoreAction::DeleteValue
        );
        let xml = build_scheduled_task_xml(Path::new(r"C:\Program Files\WinOS Rust\topbar.exe"), "--keep-taskbar", true, true, r"PC\User");
        assert!(xml.contains("HighestAvailable"));
        assert!(xml.contains("LogonTrigger"));
        assert!(xml.contains("WinOS Rust"));
    }

    #[test]
    fn source_never_writes_hklm_winlogon() {
        let src = include_str!("lib.rs");
        let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(!prod.contains("HKEY_LOCAL_MACHINE, HKCU_WINLOGON"));
        assert!(!prod.contains(r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Winlogon"));
    }
}
