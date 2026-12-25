#![windows_subsystem = "windows"]
//! Per-user installer/uninstaller for Chrome Rust (`asInvoker`, installs to `%LOCALAPPDATA%\Programs\ChromeRust\`).
use std::{
    env,
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    ptr,
};
use chrome_rust_setup::{
    HKCU_UNINSTALL, WEBVIEW2_DOWNLOAD_URL, create_shortcut, default_install_dir,
    detect_webview2_version, extract_payload_zip, reg_delete_hkcu_tree, reg_get_hkcu_str,
    reg_set_hkcu_dword, reg_set_hkcu_str, safe_desktop_dir, start_menu_dir, user_data_dir,
    wide_str,
};
use windows_sys::Win32::UI::{
    Shell::ShellExecuteW,
    WindowsAndMessaging::{
        IDCANCEL, IDNO, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_YESNO,
        MB_YESNOCANCEL, MessageBoxW, SW_SHOWNORMAL,
    },
};

const PAYLOAD_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zip"));
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn msgbox(title: &str, body: &str, flags: u32) -> i32 {
    let t = wide_str(title);
    let b = wide_str(body);
    unsafe { MessageBoxW(ptr::null_mut(), b.as_ptr(), t.as_ptr(), flags) }
}

fn open_url(url: &str) {
    let verb = wide_str("open");
    let target = wide_str(url);
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn arg_value(args: &[String], flag: &str) -> Option<PathBuf> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| PathBuf::from(&w[1]))
}

fn install(target_dir: &Path, silent: bool) -> Result<(), String> {
    let wv2_ver = detect_webview2_version();
    if wv2_ver.is_none() && !silent {
        let open_dl = msgbox(
            "Thiếu Microsoft Edge WebView2 Runtime",
            &format!(
                "Máy chưa có Microsoft Edge WebView2 Evergreen Runtime (bắt buộc để chạy Chrome Rust).\n\nLink tải chính thức từ Microsoft:\n{WEBVIEW2_DOWNLOAD_URL}\n\nBấm Yes (Có) để mở trang tải ngay, hoặc No (Không) để vẫn tiếp tục giải nén Chrome Rust."
            ),
            MB_YESNO | MB_ICONWARNING,
        );
        if open_dl == IDYES {
            open_url(WEBVIEW2_DOWNLOAD_URL);
        }
    }

    if !silent {
        let wv2_line = match wv2_ver.as_deref() {
            Some(v) => format!("• WebView2 Runtime: đã cài (v{v})"),
            None => "• WebView2 Runtime: CHƯA PHÁT HIỆN (cần cài thêm)".to_string(),
        };
        let confirm = msgbox(
            "Cài đặt Chrome Rust (Per-User)",
            &format!(
                "Cài đặt Chrome Rust riêng cho tài khoản hiện tại vào:\n{}\n\n• Không cần quyền Administrator (UAC)\n{wv2_line}\n• Tạo lối tắt Desktop và Start Menu\n• Tạo thư mục bin\\ cho yt-dlp.exe / ffmpeg.exe (tùy chọn)\n\nTiếp tục cài đặt?",
                target_dir.display()
            ),
            MB_YESNO | MB_ICONQUESTION,
        );
        if confirm != IDYES {
            return Ok(());
        }
    }

    extract_payload_zip(PAYLOAD_ZIP, target_dir)?;
    let _ = fs::create_dir_all(target_dir.join("bin"));

    let uninstaller = target_dir.join("ChromeRust_Uninstall.exe");
    if let Ok(me) = env::current_exe() {
        if me != uninstaller {
            let _ = fs::copy(&me, &uninstaller);
        }
    }

    let app_exe = target_dir.join("chrome-rust.exe");
    if app_exe.is_file() {
        if let Some(menu_dir) = start_menu_dir() {
            let _ = create_shortcut(
                &menu_dir.join("Chrome Rust.lnk"),
                &app_exe,
                "",
                "Mở trình duyệt Chrome Rust",
            );
            if uninstaller.is_file() {
                let _ = create_shortcut(
                    &menu_dir.join("Gỡ cài đặt Chrome Rust.lnk"),
                    &uninstaller,
                    "--uninstall",
                    "Gỡ cài đặt Chrome Rust",
                );
            }
        }
        if let Some(desk_dir) = safe_desktop_dir() {
            let _ = create_shortcut(
                &desk_dir.join("Chrome Rust.lnk"),
                &app_exe,
                "",
                "Mở trình duyệt Chrome Rust",
            );
        }
    }

    let _ = reg_set_hkcu_str(HKCU_UNINSTALL, "DisplayName", "Chrome Rust");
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
            "Hoàn tất cài đặt Chrome Rust",
            &format!(
                "Đã cài đặt thành công tại:\n{}\n\nLưu ý: Đặt yt-dlp.exe và ffmpeg.exe vào thư mục bin\\ (hoặc cài qua nút \"Cài công cụ tải 4K\" trong ứng dụng) để tải video 480p–4K.",
                target_dir.display()
            ),
            MB_ICONINFORMATION,
        );
    }
    Ok(())
}

fn uninstall(silent: bool) -> Result<(), String> {
    let delete_user_data = if silent {
        false
    } else {
        match msgbox(
            "Gỡ cài đặt Chrome Rust",
            "Bạn có muốn XÓA luôn dữ liệu người dùng (đăng nhập Google, lịch sử, dấu trang, cài đặt tại %LOCALAPPDATA%\\chrome-rust\\) không?\n\n• Yes (Có): Gỡ ứng dụng VÀ xóa sạch dữ liệu người dùng\n• No (Không): Chỉ gỡ ứng dụng, giữ nguyên dữ liệu\n• Cancel (Hủy): Dừng gỡ cài đặt",
            MB_YESNOCANCEL | MB_ICONQUESTION,
        ) {
            IDYES => true,
            IDNO => false,
            IDCANCEL | _ => return Ok(()),
        }
    };

    if let Some(menu_dir) = start_menu_dir() {
        let _ = fs::remove_dir_all(&menu_dir);
    }
    if let Some(desk_dir) = safe_desktop_dir() {
        let _ = fs::remove_file(desk_dir.join("Chrome Rust.lnk"));
    }

    let install_dir = reg_get_hkcu_str(HKCU_UNINSTALL, "InstallLocation")
        .map(PathBuf::from)
        .or_else(default_install_dir);
    let _ = reg_delete_hkcu_tree(HKCU_UNINSTALL);

    if delete_user_data {
        if let Some(data_dir) = user_data_dir() {
            let _ = fs::remove_dir_all(&data_dir);
        }
    }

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
        let msg = if delete_user_data {
            "Đã gỡ Chrome Rust và xóa dữ liệu người dùng tại %LOCALAPPDATA%\\chrome-rust\\."
        } else {
            "Đã gỡ Chrome Rust. Dữ liệu người dùng tại %LOCALAPPDATA%\\chrome-rust\\ vẫn được giữ nguyên."
        };
        msgbox("Hoàn tất gỡ cài đặt", msg, MB_ICONINFORMATION);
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
            None => Err("Không xác định được %LOCALAPPDATA%\\Programs\\ChromeRust.".to_string()),
        }
    };
    if let Err(err) = res {
        if !silent {
            msgbox("Lỗi Chrome Rust Setup", &err, MB_ICONWARNING);
        }
        std::process::exit(1);
    }
}
