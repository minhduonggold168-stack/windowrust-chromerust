//! Only the file-system subset of Explorer's commands belongs to the replacement.
use std::{path::Path, ptr};

#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Default,
    Directory(String),
    Select(String),
}

impl Target {
    pub fn directory(path: &str) -> Option<Self> {
        let path = path.trim().trim_matches('"');
        let path = std::path::absolute(path).ok()?;
        path.is_dir().then(|| Self::Directory(path.to_string_lossy().into_owned()))
    }

    pub fn explorer_args(args: &str) -> Option<Self> {
        let args = args.trim();
        if args.is_empty() {
            return Some(Self::Default);
        }
        if let Some((verb, target)) = args.split_once(',') {
            if verb.eq_ignore_ascii_case("/select") {
                let path = std::path::absolute(target.trim().trim_matches('"')).ok()?;
                return path.is_file().then(|| Self::Select(path.to_string_lossy().into_owned()));
            }
            if verb.eq_ignore_ascii_case("/e") || verb.eq_ignore_ascii_case("/n") {
                return Self::directory(target);
            }
        }
        Self::directory(args)
    }

    pub fn launch(&self, executable: &Path, new_window: bool) -> bool {
        let mut args = match self {
            Self::Default => vec![],
            Self::Directory(path) => vec![path.as_str()],
            Self::Select(path) => vec!["--select", path.as_str()],
        };
        if new_window {
            args.push("--new-window");
        }
        crate::launch::executable_args(executable, &args)
    }
}

pub fn windows_explorer(exe: &str) -> bool {
    exe.eq_ignore_ascii_case("explorer")
        || exe.eq_ignore_ascii_case("explorer.exe")
        || std::env::var("windir").is_ok_and(|dir| exe.eq_ignore_ascii_case(&format!(r"{dir}\explorer.exe")))
}

/// Windows' sort key of a name: comparing two keys gives Explorer's own name order, where numbers count by value, so "2"
/// comes before "10" and "1-9" before "1-10". Not `StrCmpLogicalW`: it answers in a circle for digits like `²`
/// ("11" < "²" < "9" < "11"), and a sort that notices panics, which ends the process.
pub fn name_key(s: &str) -> Vec<u8> {
    use windows_sys::Win32::Globalization::{LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE, SORT_DIGITSASNUMBERS};
    let u: Vec<u16> = s.encode_utf16().collect();
    // SAFETY: the source is `u.len()` characters long; for a sort key the size of `to` is in bytes, and nothing is written past it.
    let map = |to: *mut u8, n: usize| unsafe {
        LCMapStringEx(ptr::null(), LCMAP_SORTKEY | NORM_IGNORECASE | SORT_DIGITSASNUMBERS, u.as_ptr(), u.len() as i32, to.cast(), n as i32, ptr::null(), ptr::null(), 0).max(0) as usize
    };
    let mut b = [0u8; 1024];
    let n = map(b.as_mut_ptr(), b.len());
    if n > 0 || u.is_empty() { return b[..n].to_vec(); }
    let mut v = vec![0; map(ptr::null_mut(), 0)]; // a very long one: ask for its size first
    if !v.is_empty() { map(v.as_mut_ptr(), v.len()); }
    v
}

#[cfg(test)]
mod tests {
    use super::Target;

    #[test]
    fn a_real_file_and_directory_are_supported_but_namespaces_stay_in_windows() {
        let dir = std::env::current_dir().unwrap();
        let file = dir.join("Cargo.toml");
        assert_eq!(Target::explorer_args(&format!("/select,\"{}\"", file.display())), Some(Target::Select(file.to_string_lossy().into())));
        assert_eq!(Target::explorer_args(&format!("/e,\"{}\"", dir.display())), Some(Target::Directory(dir.to_string_lossy().into())));
        for address in ["shell:MyComputerFolder", "shell:ControlPanelFolder", "ms-settings:", "/factory,{1234} -Embedding"] {
            assert_eq!(Target::explorer_args(address), None);
        }
    }
}
