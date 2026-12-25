#![windows_subsystem = "windows"]
//! Per-user WinRust installer/uninstaller (`asInvoker`, installs to `%LOCALAPPDATA%\Programs\WinRust\`).
//! Never modifies `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell` during install.
//! Uninstaller restores `explorer.exe` first and preserves `%APPDATA%\WinRust\` user data.
use std::{
    env,
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    ptr,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_YESNO, MessageBoxW,
};
use winrust_setup::{
    HKCU_UNINSTALL, create_shortcut, default_install_dir, extract_payload_zip,
    reg_delete_hkcu_tree, reg_get_hkcu_str, reg_set_hkcu_dword, reg_set_hkcu_str,
    restore_default_explorer, start_menu_dir, wide_str,
};

const PAYLOAD_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zip"));
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn msgbox(title: &str, body: &str, flags: u32) -> i32 {
    let t = wide_str(title);
    let b = wide_str(body);
    unsafe { MessageBoxW(ptr::null_mut(), b.as_ptr(), t.as_ptr(), flags) }
}

fn arg_value(args: &[String], flag: &str) -> Option<PathBuf> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| PathBuf::from(&w[1]))
}

fn install(target_dir: &Path, silent: bool) -> Result<(), String> {
    if !silent {
        let confirm = msgbox(
            "Cài đặt WinRust (Per-User)",
            &format!(
                "Cài đặt WinRust riêng cho tài khoản hiện tại vào:\n{}\n\n• Không cần quyền Administrator (UAC)\n• Không tự động thay thế Windows Explorer\n• Tự động tạo %APPDATA%\\WinRust\\config.toml (nếu chưa có)\n\nTiếp tục cài đặt?",
                target_dir.display()
            ),
            MB_YESNO | MB_ICONQUESTION,
        );
        if confirm != IDYES {
            return Ok(());
        }
    }

    extract_payload_zip(PAYLOAD_ZIP, target_dir)?;

    let uninstaller = target_dir.join("WinRust_Uninstall.exe");
    if let Ok(me) = env::current_exe() {
        if me != uninstaller {
            let _ = fs::copy(&me, &uninstaller);
        }
    }

    let _ = winrust_common::config::ensure_user_config();

    if let Some(menu_dir) = start_menu_dir() {
        let launcher = target_dir.join("winrust-launcher.exe");
        let explorer = target_dir.join("rust-explorer.exe");
        let taskmgr = target_dir.join("rtaskmgr-win32.exe");
        if launcher.is_file() {
            let _ = create_shortcut(
                &menu_dir.join("WinRust Launcher.lnk"),
                &launcher,
                "",
                "Mở WinRust Launcher",
            );
            let _ = create_shortcut(
                &menu_dir.join("Khôi phục Explorer mặc định.lnk"),
                &launcher,
                "--restore-explorer",
                "Khôi phục Windows Explorer mặc định",
            );
        }
        if explorer.is_file() {
            let _ = create_shortcut(
                &menu_dir.join("WinRust Explorer.lnk"),
                &explorer,
                "",
                "Mở WinRust Explorer",
            );
        }
        if taskmgr.is_file() {
            let _ = create_shortcut(
                &menu_dir.join("WinRust Task Manager.lnk"),
                &taskmgr,
                "",
                "Mở WinRust Task Manager",
            );
        }
        if uninstaller.is_file() {
            let _ = create_shortcut(
                &menu_dir.join("Gỡ cài đặt WinRust.lnk"),
                &uninstaller,
                "--uninstall",
                "Gỡ cài đặt WinRust và khôi phục Explorer",
            );
        }
    }

    let _ = reg_set_hkcu_str(HKCU_UNINSTALL, "DisplayName", "WinRust");
    let _ = reg_set_hkcu_str(HKCU_UNINSTALL, "DisplayVersion", "1.0.0");
    let _ = reg_set_hkcu_str(HKCU_UNINSTALL, "Publisher", "WinRust Contributors");
    let _ = reg_set_hkcu_str(
        HKCU_UNINSTALL,
        "InstallLocation",
        &target_dir.to_string_lossy(),
    );
    let _ = reg_set_hkcu_str(
        HKCU_UNINSTALL,
        "UninstallString",
        &format!("\"{}\" --uninstall", uninstaller.display()),
    );
    let _ = reg_set_hkcu_dword(HKCU_UNINSTALL, "NoModify", 1);
    let _ = reg_set_hkcu_dword(HKCU_UNINSTALL, "NoRepair", 1);

    if !silent {
        msgbox(
            "Hoàn tất cài đặt WinRust",
            &format!(
                "Đã cài đặt thành công tại:\n{}\n\nWindows Explorer mặc định vẫn được giữ nguyên. Mở \"WinRust Launcher\" từ Start Menu để sử dụng.",
                target_dir.display()
            ),
            MB_ICONINFORMATION,
        );
    }
    Ok(())
}

fn uninstall(silent: bool) -> Result<(), String> {
    if !silent {
        let confirm = msgbox(
            "Gỡ cài đặt WinRust",
            "Trình gỡ cài đặt sẽ:\n• Khôi phục Windows Explorer mặc định (explorer.exe)\n• Xóa lối tắt Start Menu và ứng dụng WinRust\n• Giữ nguyên cấu hình cá nhân tại %APPDATA%\\WinRust\\\n\nTiếp tục gỡ?",
            MB_YESNO | MB_ICONQUESTION,
        );
        if confirm != IDYES {
            return Ok(());
        }
    }

    let restore_msg = restore_default_explorer()?;

    if let Some(menu_dir) = start_menu_dir() {
        let _ = fs::remove_dir_all(&menu_dir);
    }

    let install_dir = reg_get_hkcu_str(HKCU_UNINSTALL, "InstallLocation")
        .map(PathBuf::from)
        .or_else(default_install_dir);
    let _ = reg_delete_hkcu_tree(HKCU_UNINSTALL);

    let me = env::current_exe().ok();
    if let Some(dir) = install_dir {
        if dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if me.as_ref().is_some_and(|m| m == &p) {
                        continue;
                    }
                    if p.is_dir() {
                        let _ = fs::remove_dir_all(&p);
                    } else {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
            if let Some(ref exe) = me {
                if exe.starts_with(&dir) {
                    let cmd_str = format!(
                        "ping 127.0.0.1 -n 2 >nul & del /f /q \"{}\" & rmdir /q \"{}\"",
                        exe.display(),
                        dir.display()
                    );
                    let _ = Command::new("cmd.exe")
                        .args(["/C", &cmd_str])
                        .creation_flags(CREATE_NO_WINDOW)
                        .spawn();
                } else {
                    let _ = fs::remove_dir(&dir);
                }
            }
        }
    }

    if !silent {
        msgbox(
            "Đã gỡ cài đặt WinRust",
            &format!(
                "{restore_msg}\n\nĐã gỡ WinRust và giữ nguyên dữ liệu cấu hình trong %APPDATA%\\WinRust\\."
            ),
            MB_ICONINFORMATION,
        );
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let silent = args.iter().any(|a| a == "--silent");
    let res = if args.iter().any(|a| a == "--uninstall") {
        uninstall(silent)
    } else {
        let dir = arg_value(&args, "--dir").or_else(default_install_dir);
        match dir {
            Some(target) => install(&target, silent),
            None => Err("Không xác định được %LOCALAPPDATA%\\Programs\\WinRust.".to_string()),
        }
    };
    if let Err(err) = res {
        if !silent {
            msgbox("Lỗi WinRust Setup", &err, MB_ICONWARNING);
        }
        std::process::exit(1);
    }
}
