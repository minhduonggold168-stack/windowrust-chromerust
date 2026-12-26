//! Portable user configuration (`config.example.toml` -> `%APPDATA%\WinRust\config.toml`),
//! real Downloads folder resolution, and fallback video player discovery.
use std::{
    env,
    fs,
    io,
    path::{Path, PathBuf},
};

pub const CONFIG_EXAMPLE: &str = include_str!("../../config.example.toml");

const DEFAULT_PLAYERS: [&str; 4] = ["wmplayer.exe", "vlc.exe", "mpv.exe", "ffplay.exe"];
const VIDEO_EXTS: [&str; 11] = [
    "mp4", "mkv", "mov", "webm", "avi", "wmv", "m4v", "flv", "ts", "mpg", "mpeg",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WinRustConfig {
    pub home: String,
    pub downloads: String,
    pub video_player_fallback: String,
    pub auto_detect_players: Vec<String>,
    pub replace_explorer: bool,
}

impl Default for WinRustConfig {
    fn default() -> Self {
        Self {
            home: "%USERPROFILE%".to_string(),
            downloads: r"%USERPROFILE%\Downloads".to_string(),
            video_player_fallback: String::new(),
            auto_detect_players: DEFAULT_PLAYERS.iter().map(|s| (*s).to_string()).collect(),
            replace_explorer: false,
        }
    }
}

fn unescape_toml_string(s: &str) -> String {
    let trimmed = s.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if let Some(inner) = trimmed.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        inner.to_string()
    } else {
        trimmed.to_string()
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_string_array(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let Some(inner) = trimmed.strip_prefix('[').and_then(|v| v.strip_suffix(']')) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => {
                cur.push(ch);
                escaped = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(ch);
            }
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(ch);
            }
            ',' if !in_double && !in_single => {
                let item = unescape_toml_string(&cur);
                if !item.is_empty() {
                    out.push(item);
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let item = unescape_toml_string(&cur);
    if !item.is_empty() {
        out.push(item);
    }
    out
}

pub fn parse_config(text: &str) -> WinRustConfig {
    let mut cfg = WinRustConfig::default();
    let mut section = String::new();
    for raw_line in text.trim_start_matches('\u{feff}').lines() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            section = sec.trim().to_ascii_lowercase();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match (section.as_str(), key.as_str()) {
            ("paths", "home") => cfg.home = unescape_toml_string(val),
            ("paths", "downloads") => cfg.downloads = unescape_toml_string(val),
            ("explorer", "video_player_fallback") => {
                cfg.video_player_fallback = unescape_toml_string(val);
            }
            ("explorer", "auto_detect_players") => {
                let items = parse_string_array(val);
                if !items.is_empty() {
                    cfg.auto_detect_players = items;
                }
            }
            ("shell", "replace_explorer") => {
                cfg.replace_explorer = matches!(val.to_ascii_lowercase().as_str(), "true" | "1");
            }
            _ => {}
        }
    }
    cfg
}

pub fn expand_env_vars(raw: &str) -> String {
    let mut out = raw.to_string();
    for name in [
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "WINDIR",
        "SystemRoot",
    ] {
        let token = format!("%{name}%");
        if out.to_ascii_lowercase().contains(&token.to_ascii_lowercase()) {
            if let Ok(val) = env::var(name) {
                let lower_out = out.to_ascii_lowercase();
                let lower_tok = token.to_ascii_lowercase();
                let mut replaced = String::with_capacity(out.len());
                let mut start = 0;
                while let Some(pos) = lower_out[start..].find(&lower_tok) {
                    let abs = start + pos;
                    replaced.push_str(&out[start..abs]);
                    replaced.push_str(&val);
                    start = abs + token.len();
                }
                replaced.push_str(&out[start..]);
                out = replaced;
            }
        }
    }
    out
}

pub fn user_config_path() -> Option<PathBuf> {
    env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"WinOSRust\config.toml"))
}

pub fn ensure_user_config_at(dest: &Path, sibling_example: Option<&Path>) -> io::Result<PathBuf> {
    if dest.exists() {
        return Ok(dest.to_path_buf());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Some(src) = sibling_example.filter(|p| p.is_file()) {
        fs::copy(src, dest)?;
    } else {
        fs::write(dest, CONFIG_EXAMPLE)?;
    }
    Ok(dest.to_path_buf())
}

pub fn ensure_user_config() -> Option<PathBuf> {
    let dest = user_config_path()?;
    let sibling = env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.join("config.example.toml")));
    ensure_user_config_at(&dest, sibling.as_deref()).ok()
}

pub fn load_config() -> WinRustConfig {
    let path = ensure_user_config().or_else(user_config_path);
    match path.and_then(|p| fs::read_to_string(p).ok()) {
        Some(text) => parse_config(&text),
        None => parse_config(CONFIG_EXAMPLE),
    }
}

/// Resolves the real local Downloads directory while avoiding offline `\OneDrive\Downloads`.
pub fn resolve_real_downloads_dir(
    known_folder: Option<PathBuf>,
    user_profile: Option<PathBuf>,
) -> Option<PathBuf> {
    let local_fallback = user_profile.map(|p| p.join("Downloads"));
    if let Some(ref known) = known_folder {
        let lower = known.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
        let in_onedrive = lower.contains("\\onedrive\\") || lower.ends_with("\\onedrive");
        if in_onedrive {
            let reachable = known.is_dir() && fs::read_dir(known).is_ok();
            if !reachable {
                if let Some(ref fb) = local_fallback {
                    if fb.is_dir() {
                        return Some(fb.clone());
                    }
                }
            }
        }
        if known.is_dir() {
            return Some(known.clone());
        }
    }
    local_fallback.filter(|p| p.is_dir()).or(known_folder)
}

pub fn is_video_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| VIDEO_EXTS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn find_exe_on_path(name: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn standard_player_candidates(exe_name: &str) -> Vec<PathBuf> {
    let mut cands = Vec::new();
    let lower = exe_name.to_ascii_lowercase();
    let pf = env::var_os("ProgramFiles").map(PathBuf::from);
    let pf86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from);
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    match lower.as_str() {
        "wmplayer.exe" => {
            if let Some(ref d) = pf {
                cands.push(d.join(r"Windows Media Player\wmplayer.exe"));
            }
            if let Some(ref d) = pf86 {
                cands.push(d.join(r"Windows Media Player\wmplayer.exe"));
            }
        }
        "vlc.exe" => {
            if let Some(ref d) = pf {
                cands.push(d.join(r"VideoLAN\VLC\vlc.exe"));
            }
            if let Some(ref d) = pf86 {
                cands.push(d.join(r"VideoLAN\VLC\vlc.exe"));
            }
        }
        "mpv.exe" => {
            if let Some(ref d) = pf {
                cands.push(d.join(r"mpv\mpv.exe"));
            }
            if let Some(ref d) = local {
                cands.push(d.join(r"Programs\mpv\mpv.exe"));
                cands.push(d.join(r"mpv\mpv.exe"));
            }
        }
        "ffplay.exe" => {
            if let Some(ref d) = pf {
                cands.push(d.join(r"ffmpeg\bin\ffplay.exe"));
            }
            if let Some(ref d) = local {
                cands.push(d.join(r"Programs\ffmpeg\bin\ffplay.exe"));
            }
        }
        _ => {}
    }
    cands
}

/// Finds a fallback video player:
/// 1) Explicit `video_player_fallback` in `config.toml`
/// 2) Sibling `wintools.exe` (`player` subcommand)
/// 3) Auto-detected player (`wmplayer.exe`, `vlc.exe`, `mpv.exe`, `ffplay.exe`) on `PATH` or standard folders.
pub fn find_fallback_video_player(
    cfg: &WinRustConfig,
    exe_dir: Option<&Path>,
) -> Option<(PathBuf, Vec<String>)> {
    let explicit = cfg.video_player_fallback.trim();
    if !explicit.is_empty() {
        let expanded = expand_env_vars(explicit);
        let p = PathBuf::from(&expanded);
        if p.is_file() {
            return Some((p, Vec::new()));
        }
        if let Some(found) = find_exe_on_path(&expanded) {
            return Some((found, Vec::new()));
        }
    }
    if let Some(dir) = exe_dir {
        let wintools = dir.join("wintools.exe");
        if wintools.is_file() {
            return Some((wintools, vec!["player".to_string()]));
        }
    }
    for player in &cfg.auto_detect_players {
        let name = player.trim();
        if name.is_empty() {
            continue;
        }
        let expanded = expand_env_vars(name);
        let direct = PathBuf::from(&expanded);
        if direct.is_file() {
            return Some((direct, Vec::new()));
        }
        if let Some(on_path) = find_exe_on_path(&expanded) {
            return Some((on_path, Vec::new()));
        }
        for cand in standard_player_candidates(&expanded) {
            if cand.is_file() {
                return Some((cand, Vec::new()));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_example_parses_cleanly_without_personal_paths() {
        let lower = CONFIG_EXAMPLE.to_ascii_lowercase();
        assert!(!lower.contains(r":\users\"));
        assert!(!lower.contains(r"c:\"));
        assert!(!lower.contains(r"d:\"));
        assert!(!lower.contains(r"\onedrive\"));
        let cfg = parse_config(CONFIG_EXAMPLE);
        assert_eq!(cfg.home, "%USERPROFILE%");
        assert_eq!(cfg.downloads, r"%USERPROFILE%\Downloads");
        assert_eq!(cfg.video_player_fallback, "");
        assert_eq!(
            cfg.auto_detect_players,
            vec!["wmplayer.exe", "vlc.exe", "mpv.exe", "ffplay.exe"]
        );
        assert!(!cfg.replace_explorer);
    }

    #[test]
    fn ensure_user_config_creates_once_and_preserves_user_edits() {
        let base = env::temp_dir().join(format!("winrust-cfg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dest = base.join("WinRust").join("config.toml");
        ensure_user_config_at(&dest, None).unwrap();
        assert!(dest.is_file());
        let custom = "[explorer]\nvideo_player_fallback = \"C:\\\\Apps\\\\mpv.exe\"\n";
        fs::write(&dest, custom).unwrap();
        ensure_user_config_at(&dest, None).unwrap();
        assert_eq!(fs::read_to_string(&dest).unwrap(), custom);
        let cfg = parse_config(&fs::read_to_string(&dest).unwrap());
        assert_eq!(cfg.video_player_fallback, r"C:\Apps\mpv.exe");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_real_downloads_avoids_offline_onedrive() {
        let base = env::temp_dir().join(format!("winrust-dl-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let local_dl = base.join("Downloads");
        fs::create_dir_all(&local_dl).unwrap();
        let offline_od = base.join("OneDrive").join("Downloads");
        assert_eq!(
            resolve_real_downloads_dir(Some(offline_od), Some(base.clone())),
            Some(local_dl.clone())
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn find_fallback_prefers_explicit_player() {
        let base = env::temp_dir().join(format!("winrust-player-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let fake_player = base.join("custom-player.exe");
        fs::write(&fake_player, b"stub").unwrap();
        let cfg = WinRustConfig {
            video_player_fallback: fake_player.to_string_lossy().into_owned(),
            ..WinRustConfig::default()
        };
        assert_eq!(
            find_fallback_video_player(&cfg, None),
            Some((fake_player, Vec::new()))
        );
        assert!(is_video_extension(Path::new(r"video đã cắt\6.mp4")));
        assert!(!is_video_extension(Path::new("notes.txt")));
        let _ = fs::remove_dir_all(&base);
    }
}
