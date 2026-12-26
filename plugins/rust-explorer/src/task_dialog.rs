//! Native command links and an optional "apply to all" checkbox. Load the entry point at run time:
//! it is exported by comctl32 v6 (our manifest), but unit test executables have no manifest.
use crate::w;
use std::ptr;
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HWND},
    System::LibraryLoader::{GetProcAddress, LoadLibraryW},
    UI::Controls::{PFTASKDIALOGCALLBACK, TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TDCBF_CANCEL_BUTTON,
        TDF_ALLOW_DIALOG_CANCELLATION, TDF_USE_COMMAND_LINKS},
};

pub(super) const FIRST_ID: i32 = 101; // clear of the dialog's own IDs (e.g. IDCANCEL)

pub(super) fn choose(owner: HWND, title: &str, heading: &str, content: &str, labels: &[&str], verify: Option<&str>, callback: PFTASKDIALOGCALLBACK) -> Result<(i32, bool), String> {
    let (title, heading, content, verify) = (w(title), w(heading), (!content.is_empty()).then(|| w(content)), verify.map(w));
    let texts: Vec<_> = labels.iter().map(|s| w(s)).collect();
    let buttons: Vec<_> = texts.iter().zip(FIRST_ID..).map(|(s, id)| TASKDIALOG_BUTTON { nButtonID: id, pszButtonText: s.as_ptr() }).collect();
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32, hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_COMMAND_LINKS, dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: title.as_ptr(), pszMainInstruction: heading.as_ptr(), pszContent: content.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
        cButtons: buttons.len() as u32, pButtons: buttons.as_ptr(), nDefaultButton: FIRST_ID,
        pszVerificationText: verify.as_ref().map_or(ptr::null(), |s| s.as_ptr()), pfCallback: callback, ..Default::default()
    };
    type Dialog = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut i32) -> i32;
    unsafe {
        let lib = LoadLibraryW(w("comctl32.dll").as_ptr());
        if lib.is_null() { return Err(std::io::Error::last_os_error().to_string()); }
        let (mut id, mut checked) = (0, 0);
        let hr = GetProcAddress(lib, c"TaskDialogIndirect".as_ptr().cast()).map(|f| {
            let dialog: Dialog = std::mem::transmute(f);
            dialog(&config, &mut id, ptr::null_mut(), &mut checked)
        });
        FreeLibrary(lib);
        let hr = hr.ok_or("TaskDialogIndirect is missing")?;
        if hr < 0 { return Err(format!("TaskDialogIndirect: 0x{hr:08X}")); }
        Ok((id, checked != 0))
    }
}