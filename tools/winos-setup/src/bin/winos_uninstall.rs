#![windows_subsystem = "windows"]
//! Standalone Administrator uninstaller for WinOS Rust (`requireAdministrator`).
use std::{env, fs, os::windows::process::CommandExt, path::PathBuf, process::Command, ptr};
use windows_sys::Win32::{
    System::Registry::HKEY_LOCAL_MACHINE,
    UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_YESNO,
        MessageBoxW,
    },
};
use winos_setup::{
    HKLM_UNINSTALL, all_users_start_menu_dir, apply_program_files_acl, configure_post_install,
    default_machine_install_dir, delete_winos_scheduled_tasks, ensure_elevated_or_relaunch,
    is_safe_uninstall_dir, prepare_clean_for_inno, public_desktop_dir, reg_delete_tree,
    reg_get_str, restore_default_explorer_with_backup, restore_ifeo_taskmgr,
    schedule_delete_on_reboot, stop_winos_processes, wide_str,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn msgbox(title: &str, body: &str, flags: u32) -> i32 {
    let t = wide_str(title);
    let b = wide_str(body);
    unsafe { MessageBoxW(ptr::null_mut(), b.as_ptr(), t.as_ptr(), flags) }
}

fn arg_value(args: &[String], flag: &str) -> Option<PathBuf> {
    args.windows(2).find(|w| w[0] == flag).map(|w| PathBuf::from(&w[1]))
}

fn uninstall(silent: bool, purge_data: bool) -> Result<(), String> {
    if !silent
        && msgbox(
            "Gỡ cài đặt WinOS Rust",
            "Gỡ WinOS Rust sẽ dừng tiến trình, khôi phục Windows Explorer mặc định, xóa tác vụ \\WinOS_Topbar & \\WinOS_TaskMgr, và xóa C:\\Program Files\\WinOS Rust.\n\nTiếp tục?",
            MB_YESNO | MB_ICONQUESTION,
        ) != IDYES
    {
        return Ok(());
    }
    stop_winos_processes(std::process::id());
    delete_winos_scheduled_tasks();
    let _ = restore_ifeo_taskmgr();
    let restore_msg = restore_default_explorer_with_backup()?;

    let install_dir = reg_get_str(HKEY_LOCAL_MACHINE, HKLM_UNINSTALL, "InstallLocation")
        .map(PathBuf::from)
        .unwrap_or_else(default_machine_install_dir);

    let _ = fs::remove_dir_all(all_users_start_menu_dir());
    if let Some(desk) = public_desktop_dir() {
        let _ = fs::remove_file(desk.join("WinOS Rust Control Center.lnk"));
        let _ = fs::remove_file(desk.join("Rust Explorer.lnk"));
        let _ = fs::remove_file(desk.join("ChromeRust.lnk"));
    }
    let _ = reg_delete_tree(HKEY_LOCAL_MACHINE, HKLM_UNINSTALL);

    let remove_data = if silent {
        purge_data
    } else {
        msgbox(
            "Dữ liệu người dùng WinOS Rust",
            "Xóa luôn cấu hình %APPDATA%\\WinOSRust và %LOCALAPPDATA%\\WinOSRust?\nChọn \"No\" để giữ lại.",
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    };
    if remove_data {
        if let Some(a) = env::var_os("APPDATA").map(PathBuf::from) {
            let _ = fs::remove_dir_all(a.join("WinOSRust"));
        }
        if let Some(l) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            let _ = fs::remove_dir_all(l.join("WinOSRust"));
        }
    }

    let me = env::current_exe().ok();
    if install_dir.is_dir() && is_safe_uninstall_dir(&install_dir) {
        if let Ok(entries) = fs::read_dir(&install_dir) {
            for e in entries.flatten() {
                let p = e.path();
                if me.as_ref().is_some_and(|m| m == &p) { continue; }
                if p.is_dir() { let _ = fs::remove_dir_all(&p); } else { let _ = fs::remove_file(&p); }
            }
        }
        if let Some(ref exe) = me {
            if exe.starts_with(&install_dir) {
                schedule_delete_on_reboot(exe);
                schedule_delete_on_reboot(&install_dir);
                let cmd = format!(
                    "ping 127.0.0.1 -n 2 >nul & del /f /q \"{}\" & rmdir /s /q \"{}\"",
                    exe.display(),
                    install_dir.display()
                );
                let _ = Command::new("cmd.exe").args(["/C", &cmd]).creation_flags(CREATE_NO_WINDOW).spawn();
            } else {
                let _ = fs::remove_dir_all(&install_dir);
            }
        }
    }
    if !silent {
        msgbox("Đã gỡ cài đặt WinOS Rust", &restore_msg, MB_ICONINFORMATION);
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let silent = args.iter().any(|a| a == "--silent");
    let purge_data = args.iter().any(|a| a == "--purge-data");
    match ensure_elevated_or_relaunch() {
        Ok(true) => {}
        Ok(false) => return,
        Err(err) => {
            if !silent { msgbox("Yêu cầu quyền Administrator", &err, MB_ICONWARNING); }
            std::process::exit(1);
        }
    }
    if args.iter().any(|a| a == "--prepare-install") {
        let dir = arg_value(&args, "--dir").unwrap_or_else(default_machine_install_dir);
        if let Err(e) = prepare_clean_for_inno(&dir) {
            if !silent { msgbox("Lỗi chuẩn bị cài đặt", &e, MB_ICONWARNING); }
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|a| a == "--apply-acl") {
        let dir = arg_value(&args, "--dir").unwrap_or_else(default_machine_install_dir);
        let _ = apply_program_files_acl(&dir);
        return;
    }
    if args.iter().any(|a| a == "--configure-install") {
        let dir = arg_value(&args, "--dir").unwrap_or_else(default_machine_install_dir);
        let oxid = args.iter().any(|a| a == "--oxid");
        let mode_az = !args.iter().any(|a| a == "--mode-overlay");
        let integrate_tools = args.iter().any(|a| a == "--integrate-tools");
        let _ = configure_post_install(&dir, oxid, mode_az, integrate_tools);
        return;
    }
    if args.iter().any(|a| a == "--prepare-uninstall") {
        stop_winos_processes(std::process::id());
        delete_winos_scheduled_tasks();
        let _ = restore_ifeo_taskmgr();
        let _ = restore_default_explorer_with_backup();
        return;
    }
    if let Err(e) = uninstall(silent, purge_data) {
        if !silent { msgbox("Lỗi gỡ cài đặt", &e, MB_ICONWARNING); }
        std::process::exit(1);
    }
}
