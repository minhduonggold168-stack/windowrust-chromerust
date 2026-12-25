//! Safe Win32/COM file dialogs, real Downloads resolution (avoiding offline OneDrive),
//! disk free-space check, UTF-16 `ShellExecuteExW` with `0x80040900` fallback, and
//! `ILCreateFromPathW` + `SHOpenFolderAndSelectItems` + `ILFree`.
use std::{
    env,
    ffi::OsStr,
    fs,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    Win32::{
        Foundation::{GetLastError, HWND, RPC_E_CHANGED_MODE},
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::Com::{
            CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
            CoInitializeEx, CoUninitialize,
        },
        UI::{
            Shell::{
                Common::ITEMIDLIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
                FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog,
                ILCreateFromPathW, ILFree, IShellItem, OAIF_ALLOW_REGISTRATION, OAIF_EXEC,
                OPENASINFO, SEE_MASK_FLAG_NO_UI, SEE_MASK_INVOKEIDLIST, SHCreateItemFromParsingName,
                SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems, SHOpenWithDialog,
                SIGDN_FILESYSPATH, ShellExecuteExW,
            },
            WindowsAndMessaging::{
                IDNO, IDOK, IDYES, MB_ICONWARNING, MB_OKCANCEL, MB_YESNO, MB_YESNOCANCEL,
                MessageBoxW, SW_SHOWNORMAL,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};
use webview2_com::take_pwstr;

pub const LOW_DISK_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB
pub const ERR_APP_NOT_REGISTERED_0X80040900: u32 = 0x8004_0900;
const ERROR_FILE_NOT_FOUND_CODE: u32 = 2;
const ERROR_PATH_NOT_FOUND_CODE: u32 = 3;
const ERROR_SHARING_VIOLATION_CODE: u32 = 32;
const ERROR_NO_ASSOCIATION_CODE: u32 = 1155;
const SE_ERR_ASSOCINCOMPLETE_CODE: usize = 27;
const SE_ERR_NOASSOC_CODE: usize = 31;

const FALLBACK_PLAYERS: [&str; 4] = ["wmplayer.exe", "vlc.exe", "mpv.exe", "ffplay.exe"];
const MEDIA_EXTS: [&str; 11] = [
    "mp4", "webm", "mkv", "mov", "avi", "wmv", "m4v", "m4a", "mp3", "wav", "ogg",
];

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init_sta() -> Result<Self, String> {
        let hr = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
        };
        if hr.0 == 0 || hr.0 == 1 {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr.0 == RPC_E_CHANGED_MODE.0 {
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

struct PidlGuard(*mut ITEMIDLIST);

impl Drop for PidlGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ILFree(Some(self.0)) };
        }
    }
}

pub fn to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

pub fn is_onedrive_path(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    lower.contains("\\onedrive\\") || lower.ends_with("\\onedrive")
}

/// Resolves the real local Downloads directory while strictly blocking `FOLDERID_Documents`
/// and `\OneDrive\` paths.
pub fn resolve_real_downloads_dir(
    known_downloads: Option<PathBuf>,
    user_profile: Option<PathBuf>,
) -> PathBuf {
    if let Some(known) = known_downloads {
        if !is_onedrive_path(&known) {
            let reachable = known.is_dir() && fs::read_dir(&known).is_ok();
            if reachable {
                return known;
            }
            if !known.exists() && fs::create_dir_all(&known).is_ok() {
                return known;
            }
        }
    }
    if let Some(profile) = user_profile {
        if !is_onedrive_path(&profile) {
            let local_dl = profile.join("Downloads");
            if local_dl.is_dir() || fs::create_dir_all(&local_dl).is_ok() {
                return local_dl;
            }
        }
    }
    let fallback = dirs::data_local_dir()
        .unwrap_or_else(env::temp_dir)
        .join("chrome-rust")
        .join("downloads");
    let _ = fs::create_dir_all(&fallback);
    fallback
}

pub fn default_downloads_dir() -> PathBuf {
    resolve_real_downloads_dir(dirs::download_dir(), env::var_os("USERPROFILE").map(PathBuf::from))
}

pub fn is_media_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| MEDIA_EXTS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Strips `\\?\` extended-length prefixes (preserving `\\?\UNC\`) after verifying existence.
pub fn normalize_shell_path(path: &Path) -> Result<PathBuf, String> {
    if !path.exists() {
        return Err(format!("Không tìm thấy tệp tại: {}", path.display()));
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

pub fn free_disk_space_bytes(dir: &Path) -> Option<u64> {
    let mut probe = dir;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    let wide = to_wide_null(probe.as_os_str());
    let mut avail = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut avail),
            None,
            None,
        )
    };
    ok.is_ok().then_some(avail)
}

fn msgbox(owner_hwnd: isize, title: &str, body: &str, flags: u32) -> i32 {
    let t = to_wide_null(OsStr::new(title));
    let b = to_wide_null(OsStr::new(body));
    unsafe {
        MessageBoxW(
            Some(HWND(owner_hwnd as *mut _)),
            PCWSTR(b.as_ptr()),
            PCWSTR(t.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(flags),
        )
        .0
    }
}

/// Warns clearly if the target drive has less than `LOW_DISK_BYTES` (2 GiB) free.
/// Returns `true` to continue, `false` if the user chose to abort.
pub fn confirm_disk_space_if_low(owner_hwnd: isize, dir: &Path) -> bool {
    let Some(avail) = free_disk_space_bytes(dir) else {
        return true;
    };
    if avail >= LOW_DISK_BYTES {
        return true;
    }
    let avail_mb = avail as f64 / (1024.0 * 1024.0);
    let body = format!(
        "Ổ đĩa chứa thư mục lưu đang sắp đầy!\n\nThư mục: {}\nDung lượng trống: {:.0} MB (dưới 2 GB)\n\nNên chọn ổ đĩa khác (ví dụ ổ D:) để tránh đầy ổ hệ thống C:.\n\nBạn vẫn muốn tiếp tục tải vào đây?",
        dir.display(),
        avail_mb
    );
    msgbox(
        owner_hwnd,
        "Cảnh báo dung lượng ổ đĩa — Chrome Rust",
        &body,
        MB_YESNO.0 | MB_ICONWARNING.0,
    ) == IDYES.0
}

fn set_dialog_initial_folder_open(dialog: &IFileOpenDialog, dir: &Path) {
    if dir.is_dir() && !is_onedrive_path(dir) {
        let h = HSTRING::from(dir.as_os_str());
        if let Ok(item) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&h, None) } {
            let _ = unsafe { dialog.SetFolder(&item) };
        }
    }
}

fn set_dialog_initial_folder_save(dialog: &IFileSaveDialog, dir: &Path) {
    if dir.is_dir() && !is_onedrive_path(dir) {
        let h = HSTRING::from(dir.as_os_str());
        if let Ok(item) = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&h, None) } {
            let _ = unsafe { dialog.SetFolder(&item) };
        }
    }
}

pub fn pick_folder_dialog_with_initial(
    owner_hwnd: isize,
    title: &str,
    initial_dir: Option<&Path>,
) -> Option<PathBuf> {
    let _com = ComGuard::init_sta().ok()?;
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .ok()?;
        let ht = HSTRING::from(title);
        dialog.SetTitle(&ht).ok()?;
        if let Some(dir) = initial_dir {
            set_dialog_initial_folder_open(&dialog, dir);
        }
        if dialog.Show(Some(HWND(owner_hwnd as *mut _))).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = take_pwstr(pwstr);
        (!path.is_empty()).then(|| PathBuf::from(path))
    }
}

pub fn save_file_dialog(
    owner_hwnd: isize,
    initial_dir: &Path,
    suggested_name: &str,
) -> Option<PathBuf> {
    let _com = ComGuard::init_sta().ok()?;
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(opts | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .ok()?;
        dialog.SetTitle(w!("Lưu tệp tải xuống")).ok()?;
        set_dialog_initial_folder_save(&dialog, initial_dir);
        let h_name = HSTRING::from(suggested_name);
        let _ = dialog.SetFileName(&h_name);
        if let Some(ext) = Path::new(suggested_name).extension().and_then(|e| e.to_str()) {
            if !ext.is_empty() {
                let h_ext = HSTRING::from(ext);
                let _ = dialog.SetDefaultExtension(&h_ext);
            }
        }
        if dialog.Show(Some(HWND(owner_hwnd as *mut _))).is_err() {
            return None;
        }
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = take_pwstr(pwstr);
        (!path.is_empty()).then(|| PathBuf::from(path))
    }
}

/// Opens the containing folder and highlights `path` via Shell PIDL API
/// (`ILCreateFromPathW` + `SHOpenFolderAndSelectItems` + `ILFree`).
/// Never calls `explorer.exe /select,...`.
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let clean = normalize_shell_path(path)?;
    let _com = ComGuard::init_sta()?;
    let wide = to_wide_null(clean.as_os_str());
    let pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
    if pidl.is_null() {
        return Err(format!("Không thể định vị tệp tại: {}", clean.display()));
    }
    let _pidl_guard = PidlGuard(pidl);
    let hr = unsafe { SHOpenFolderAndSelectItems(pidl, None, 0) };
    if let Err(e) = hr {
        return Err(format!(
            "SHOpenFolderAndSelectItems thất bại: 0x{:08X}",
            e.code().0 as u32
        ));
    }
    Ok(())
}

pub fn show_reveal_error(owner_hwnd: isize, msg: &str) {
    msgbox(
        owner_hwnd,
        "Không tìm thấy tệp — Chrome Rust",
        msg,
        MB_ICONWARNING.0,
    );
}

pub fn open_folder_shell(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("Không tìm thấy thư mục tại: {}", dir.display()));
    }
    let _com = ComGuard::init_sta()?;
    let dir_w = to_wide_null(dir.as_os_str());
    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI;
    sei.lpVerb = w!("open");
    sei.lpFile = PCWSTR(dir_w.as_ptr());
    sei.nShow = SW_SHOWNORMAL.0;
    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok.is_ok() && (sei.hInstApp.0 as isize) > 32 {
        Ok(())
    } else {
        Err(format!("Không mở được thư mục: {}", dir.display()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenFailureKind {
    AppNotRegistered0x80040900,
    NoAssociation,
    SharingViolation,
    NotFound,
    Other(u32),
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

pub fn format_open_error_vi(path: &Path, kind: OpenFailureKind, raw_code: u32) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    match kind {
        OpenFailureKind::AppNotRegistered0x80040900 => format!(
            "Không thể mở \"{name}\" do ứng dụng mặc định của Windows bị thiếu hoặc lỗi đăng ký (mã lỗi 0x80040900)."
        ),
        OpenFailureKind::NoAssociation => format!(
            "Chưa có ứng dụng mặc định để mở \"{name}\" (mã lỗi {raw_code} / 0x{raw_code:08X})."
        ),
        OpenFailureKind::SharingViolation => format!(
            "Tệp \"{name}\" đang bị khóa bởi tiến trình khác (mã lỗi 32 / ERROR_SHARING_VIOLATION)."
        ),
        OpenFailureKind::NotFound => format!("Không tìm thấy tệp tại: {}", path.display()),
        OpenFailureKind::Other(c) => format!("Không thể mở \"{name}\" (mã lỗi {c} / 0x{c:08X})."),
    }
}

pub fn open_shell_item(
    owner_hwnd: isize,
    path: &Path,
) -> Result<(), (OpenFailureKind, u32, String)> {
    let clean = normalize_shell_path(path)
        .map_err(|msg| (OpenFailureKind::NotFound, ERROR_FILE_NOT_FOUND_CODE, msg))?;
    let _com = ComGuard::init_sta().map_err(|msg| (OpenFailureKind::Other(1), 1, msg))?;

    let file_w = to_wide_null(clean.as_os_str());
    let parent_w = clean.parent().map(|d| to_wide_null(d.as_os_str()));

    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_INVOKEIDLIST | SEE_MASK_FLAG_NO_UI;
    sei.hwnd = HWND(owner_hwnd as *mut _);
    sei.lpVerb = w!("open");
    sei.lpFile = PCWSTR(file_w.as_ptr());
    sei.lpDirectory = parent_w
        .as_ref()
        .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr()));
    sei.nShow = SW_SHOWNORMAL.0;

    let ok = unsafe { ShellExecuteExW(&mut sei) };
    let hinst = sei.hInstApp.0 as isize;
    if ok.is_ok() && hinst > 32 {
        return Ok(());
    }
    let win32_err = unsafe { GetLastError().0 };
    let raw = if win32_err != 0 {
        win32_err
    } else {
        hinst.max(0) as u32
    };
    let kind = classify_open_error(win32_err, hinst.max(0) as usize);
    let msg = format_open_error_vi(&clean, kind, raw);
    Err((kind, raw, msg))
}

pub fn show_open_with_dialog(owner_hwnd: isize, path: &Path) -> Result<(), String> {
    let file_w = to_wide_null(path.as_os_str());
    let info = OPENASINFO {
        pcszFile: PCWSTR(file_w.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
    };
    unsafe { SHOpenWithDialog(Some(HWND(owner_hwnd as *mut _)), &info) }
        .map_err(|e| format!("SHOpenWithDialog thất bại: 0x{:08X}", e.code().0 as u32))
}

fn find_on_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let p = dir.join(exe_name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn find_fallback_video_player() -> Option<PathBuf> {
    let pf = env::var_os("ProgramFiles").map(PathBuf::from);
    let pf86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    for exe in FALLBACK_PLAYERS {
        if let Some(p) = find_on_path(exe) {
            return Some(p);
        }
        let cands: Vec<PathBuf> = match exe {
            "wmplayer.exe" => [pf.as_ref(), pf86.as_ref()]
                .into_iter()
                .flatten()
                .map(|d| d.join(r"Windows Media Player\wmplayer.exe"))
                .collect(),
            "vlc.exe" => [pf.as_ref(), pf86.as_ref()]
                .into_iter()
                .flatten()
                .map(|d| d.join(r"VideoLAN\VLC\vlc.exe"))
                .collect(),
            "mpv.exe" => [pf.as_ref(), local.as_ref()]
                .into_iter()
                .flatten()
                .flat_map(|d| [d.join(r"mpv\mpv.exe"), d.join(r"Programs\mpv\mpv.exe")])
                .collect(),
            "ffplay.exe" => [pf.as_ref(), local.as_ref()]
                .into_iter()
                .flatten()
                .flat_map(|d| {
                    [
                        d.join(r"ffmpeg\bin\ffplay.exe"),
                        d.join(r"Programs\ffmpeg\bin\ffplay.exe"),
                    ]
                })
                .collect(),
            _ => Vec::new(),
        };
        if let Some(found) = cands.into_iter().find(|p| p.is_file()) {
            return Some(found);
        }
    }
    None
}

pub enum OpenFallbackAction {
    PlayInInternalTab(PathBuf),
    OpenedExternal,
    Dismissed,
}

pub fn open_file_interactive(owner_hwnd: isize, path: &Path) -> OpenFallbackAction {
    let Err((kind, _raw, msg)) = open_shell_item(owner_hwnd, path) else {
        return OpenFallbackAction::OpenedExternal;
    };
    if matches!(kind, OpenFailureKind::NotFound) {
        msgbox(owner_hwnd, "Không tìm thấy tệp — Chrome Rust", &msg, MB_ICONWARNING.0);
        return OpenFallbackAction::Dismissed;
    }

    if is_media_extension(path) {
        let player = find_fallback_video_player();
        let choice_hint = if let Some(ref p) = player {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.to_string_lossy().into_owned());
            format!(
                "• Yes (Có): Xem trực tiếp trong tab video nội bộ của Chrome Rust\n• No (Không): Mở bằng {name} hoặc chọn ứng dụng khác (Open With)\n• Cancel (Hủy): Đóng"
            )
        } else {
            "• Yes (Có): Xem trực tiếp trong tab video nội bộ của Chrome Rust\n• No (Không): Mở hộp thoại chọn ứng dụng khác (Open With)\n• Cancel (Hủy): Đóng"
                .to_string()
        };
        let body = format!("{msg}\n\nBạn muốn làm gì?\n{choice_hint}");
        match msgbox(
            owner_hwnd,
            "Không thể mở video — Chrome Rust",
            &body,
            MB_YESNOCANCEL.0 | MB_ICONWARNING.0,
        ) {
            x if x == IDYES.0 => OpenFallbackAction::PlayInInternalTab(path.to_path_buf()),
            x if x == IDNO.0 => {
                if let Some(p) = player {
                    let pname = p
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.to_string_lossy().into_owned());
                    let sub_ans = msgbox(
                        owner_hwnd,
                        "Chọn trình phát ngoài — Chrome Rust",
                        &format!(
                            "Bấm Yes (Có) để mở bằng {pname}.\nBấm No (Không) để mở hộp thoại Open With."
                        ),
                        MB_YESNO.0 | MB_ICONWARNING.0,
                    );
                    if sub_ans == IDYES.0 {
                        if Command::new(&p).arg(path).spawn().is_ok() {
                            return OpenFallbackAction::OpenedExternal;
                        }
                    }
                }
                if show_open_with_dialog(owner_hwnd, path).is_ok() {
                    OpenFallbackAction::OpenedExternal
                } else {
                    OpenFallbackAction::Dismissed
                }
            }
            _ => OpenFallbackAction::Dismissed,
        }
    } else {
        let body = format!(
            "{msg}\n\nBấm OK để chọn ứng dụng khác (Open With), hoặc Cancel để đóng."
        );
        if msgbox(
            owner_hwnd,
            "Không thể mở tệp — Chrome Rust",
            &body,
            MB_OKCANCEL.0 | MB_ICONWARNING.0,
        ) == IDOK.0
            && show_open_with_dialog(owner_hwnd, path).is_ok()
        {
            OpenFallbackAction::OpenedExternal
        } else {
            OpenFallbackAction::Dismissed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vietnamese_path_with_spaces_normalizes_and_strips_verbatim() {
        let base = env::temp_dir()
            .join(format!("chromerust-shellio-{}", std::process::id()))
            .join("video đã cắt");
        let _ = fs::remove_dir_all(base.parent().unwrap());
        fs::create_dir_all(&base).unwrap();
        let file = base.join("clip thử 6.mp4");
        fs::write(&file, b"demo").unwrap();

        let wide = to_wide_null(file.as_os_str());
        assert_eq!(wide.last().copied(), Some(0));
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 1]).unwrap(),
            file.to_string_lossy()
        );

        let verbatim = PathBuf::from(format!(r"\\?\{}", file.display()));
        assert_eq!(normalize_shell_path(&verbatim).unwrap(), file);
        let _ = fs::remove_dir_all(base.parent().unwrap());
    }

    #[test]
    fn blocks_onedrive_documents_and_offline_onedrive_downloads() {
        assert!(is_onedrive_path(Path::new(r"C:\Users\Demo\OneDrive\Documents")));
        assert!(is_onedrive_path(Path::new(r"C:\Users\Demo\OneDrive\Downloads")));
        assert!(!is_onedrive_path(Path::new(r"C:\Users\Demo\Downloads")));

        let base = env::temp_dir().join(format!("chromerust-dl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let local_dl = base.join("Downloads");
        fs::create_dir_all(&local_dl).unwrap();
        let od_docs = base.join("OneDrive").join("Documents");
        fs::create_dir_all(&od_docs).unwrap();
        assert_eq!(
            resolve_real_downloads_dir(Some(od_docs), Some(base.clone())),
            local_dl
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn nonexistent_path_rejected_without_shell_fallback() {
        let missing = Path::new(r"Z:\__chromerust_missing__\video đã cắt\6.mp4");
        let err_rev = reveal_in_explorer(missing).unwrap_err();
        assert!(err_rev.contains("Không tìm thấy tệp tại:"), "{err_rev}");
        let (kind, _, err_open) = open_shell_item(0, missing).unwrap_err();
        assert_eq!(kind, OpenFailureKind::NotFound);
        assert!(err_open.contains("Không tìm thấy tệp tại:"), "{err_open}");
    }

    #[test]
    fn classifies_0x80040900_and_formats_vietnamese_error() {
        assert_eq!(
            classify_open_error(ERR_APP_NOT_REGISTERED_0X80040900, 0),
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
            classify_open_error(0, SE_ERR_ASSOCINCOMPLETE_CODE),
            OpenFailureKind::NoAssociation
        );
        assert_eq!(
            classify_open_error(ERROR_SHARING_VIOLATION_CODE, 0),
            OpenFailureKind::SharingViolation
        );
        let msg = format_open_error_vi(
            Path::new(r"video đã cắt\6.mp4"),
            OpenFailureKind::AppNotRegistered0x80040900,
            ERR_APP_NOT_REGISTERED_0X80040900,
        );
        assert!(msg.contains("0x80040900"), "{msg}");
        assert!(is_media_extension(Path::new(r"a\b.MP4")));
        assert!(!is_media_extension(Path::new(r"a\b.txt")));
    }
}
