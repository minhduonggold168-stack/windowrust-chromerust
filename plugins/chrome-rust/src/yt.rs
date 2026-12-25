use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

const INNERTUBE_ENDPOINT: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
const OEMBED_ENDPOINT: &str = "https://www.youtube.com/oembed";
const YTDLP_RELEASE_URL: &str =
    "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const FFMPEG_RELEASE_URL: &str =
    "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";

const MAX_FILENAME_CHARS: usize = 100;
const PROGRESS_THROTTLE: Duration = Duration::from_millis(120);
pub const THUMBNAIL_MIN_VALID_BYTES: u64 = 2048;

const ANDROID_UA: &str = "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip";
const IOS_UA: &str = "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";
const TV_UA: &str = "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ToolPaths {
    pub ytdlp: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VideoStreamOption {
    pub id: String,
    pub format_selector: String,
    pub height: u32,
    pub fps: Option<u32>,
    pub quality_label: String,
    pub vcodec: String,
    pub ext: String,
    pub needs_merge: bool,
    pub needs_ffmpeg: bool,
    pub is_lightest: bool,
    pub is_4k: bool,
    pub size_bytes: Option<u64>,
    pub size_label: String,
    #[serde(skip_serializing)]
    pub direct_url: Option<String>,
    #[serde(skip_serializing)]
    pub user_agent: Option<String>,
    pub use_ytdlp: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioStreamOption {
    pub id: String,
    pub format_selector: String,
    pub label: String,
    pub ext: String,
    pub abr_kbps: Option<u32>,
    pub needs_ffmpeg: bool,
    pub convert_mp3: bool,
    pub size_bytes: Option<u64>,
    pub size_label: String,
    #[serde(skip_serializing)]
    pub direct_url: Option<String>,
    #[serde(skip_serializing)]
    pub user_agent: Option<String>,
    pub use_ytdlp: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ThumbnailInfo {
    pub url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub size_bytes: Option<u64>,
    pub quality_label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct VideoInfo {
    pub video_id: String,
    pub title: String,
    pub author: String,
    pub duration_secs: Option<u64>,
    pub is_live: bool,
    pub live_status: Option<String>,
    pub video_streams: Vec<VideoStreamOption>,
    pub audio_streams: Vec<AudioStreamOption>,
    pub thumbnail: Option<ThumbnailInfo>,
    pub source: String,
    pub note: Option<String>,
    pub ytdlp_available: bool,
    pub ffmpeg_available: bool,
    pub button_label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DownloadProgress {
    pub video_id: String,
    pub stream_id: String,
    pub kind: String,
    pub state: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: Option<f32>,
    pub speed_bps: Option<f64>,
    pub eta: Option<String>,
    pub file_path: Option<String>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolInstallProgress {
    pub state: String,
    pub percent: Option<f32>,
    pub message: String,
    pub ytdlp_path: Option<String>,
    pub ffmpeg_path: Option<String>,
}

pub type ProbeCache = Arc<Mutex<HashMap<String, VideoInfo>>>;

pub fn new_probe_cache() -> ProbeCache {
    Arc::new(Mutex::new(HashMap::new()))
}

pub fn clear_probe_cache(cache: &ProbeCache) {
    if let Ok(mut g) = cache.lock() {
        g.clear();
    }
}

struct ClientProfile {
    name: &'static str,
    client_name_header: &'static str,
    client_version: &'static str,
    user_agent: &'static str,
}

const CLIENT_PROFILES: &[ClientProfile] = &[
    ClientProfile {
        name: "ANDROID",
        client_name_header: "3",
        client_version: "20.10.38",
        user_agent: ANDROID_UA,
    },
    ClientProfile {
        name: "IOS",
        client_name_header: "5",
        client_version: "20.10.4",
        user_agent: IOS_UA,
    },
    ClientProfile {
        name: "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
        client_name_header: "85",
        client_version: "2.0",
        user_agent: TV_UA,
    },
];

pub fn build_client() -> Result<Client, reqwest::Error> {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .build()
}

pub fn download_dir() -> PathBuf {
    crate::shell_io::default_downloads_dir()
}

/// Lookup order: (1) user-configured tools dir, (2) `<exe_dir>\bin\`, (3) beside current exe,
/// (4) `%LOCALAPPDATA%\chrome-rust\bin\`, (5) legacy `app_tools_dir` (`tools\`), (6) system `PATH`.
pub fn find_tool(
    exe_name: &str,
    configured_tools_dir: Option<&Path>,
    app_tools_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(dir) = configured_tools_dir {
        if !dir.as_os_str().is_empty() {
            let p = dir.join(exe_name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let bin_dir = dir.join("bin").join(exe_name);
            if bin_dir.is_file() {
                return Some(bin_dir);
            }
            let local = dir.join(exe_name);
            if local.is_file() {
                return Some(local);
            }
        }
    }
    if let Some(local_data) = dirs::data_local_dir() {
        let bin_p = local_data.join("chrome-rust").join("bin").join(exe_name);
        if bin_p.is_file() {
            return Some(bin_p);
        }
    }
    if let Some(dir) = app_tools_dir {
        let p = dir.join(exe_name);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn detect_tools(configured_tools_dir: Option<&Path>, app_tools_dir: Option<&Path>) -> ToolPaths {
    ToolPaths {
        ytdlp: find_tool("yt-dlp.exe", configured_tools_dir, app_tools_dir),
        ffmpeg: find_tool("ffmpeg.exe", configured_tools_dir, app_tools_dir),
    }
}

fn is_valid_video_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn extract_video_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    let without_scheme = if let Some(rest) = trimmed.strip_prefix("https://") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        rest
    } else if trimmed.contains("://") {
        return None;
    } else {
        trimmed
    };

    let no_fragment = without_scheme.split('#').next().unwrap_or("");
    let (authority_raw, path_and_query) = match no_fragment.find('/') {
        Some(idx) => (&no_fragment[..idx], &no_fragment[idx..]),
        None => (no_fragment, ""),
    };

    let host_only = authority_raw
        .rsplit('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    let (path, query) = match path_and_query.find('?') {
        Some(idx) => (&path_and_query[..idx], &path_and_query[idx + 1..]),
        None => (path_and_query, ""),
    };

    if host_only == "youtu.be" || host_only == "www.youtu.be" {
        let seg = path.trim_start_matches('/').split('/').next().unwrap_or("");
        return is_valid_video_id(seg).then(|| seg.to_string());
    }

    let is_yt_host = matches!(
        host_only.as_str(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com"
    );
    if !is_yt_host {
        return None;
    }

    let mut segs = path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty());
    match segs.next() {
        Some("watch") => {
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    if k == "v" && is_valid_video_id(v) {
                        return Some(v.to_string());
                    }
                }
            }
            None
        }
        Some("shorts" | "embed" | "live" | "v") => {
            let id = segs.next().unwrap_or("");
            is_valid_video_id(id).then(|| id.to_string())
        }
        _ => None,
    }
}

fn is_windows_reserved_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn sanitize_filename(name: &str) -> String {
    let mut cleaned = String::with_capacity(name.len().min(MAX_FILENAME_CHARS * 4));
    let mut prev_space = false;

    for ch in name.chars() {
        let mapped = match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if mapped == ' ' {
            if !prev_space {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            cleaned.push(mapped);
            prev_space = false;
        }
    }

    let trimmed = cleaned.trim().trim_matches('.');
    let mut out: String = trimmed.chars().take(MAX_FILENAME_CHARS).collect();
    let final_trim = out.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    out.truncate(final_trim.len());

    if out.is_empty() {
        return "youtube_video".to_string();
    }

    if is_windows_reserved_name(&out) {
        out.insert(0, '_');
        if out.chars().count() > MAX_FILENAME_CHARS {
            out = out.chars().take(MAX_FILENAME_CHARS).collect();
            let t = out.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
            out.truncate(t.len());
        }
    }

    if out.is_empty() {
        "youtube_video".to_string()
    } else {
        out
    }
}

pub fn format_size(bytes: Option<u64>) -> String {
    match bytes {
        None => "auto".to_string(),
        Some(b) if b >= 1_073_741_824 => format!("{:.2} GB", b as f64 / 1_073_741_824.0),
        Some(b) if b >= 1_048_576 => format!("{:.1} MB", b as f64 / 1_048_576.0),
        Some(b) if b >= 1_024 => format!("{:.0} KB", b as f64 / 1_024.0),
        Some(b) => format!("{b} B"),
    }
}

pub fn unique_output_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let clean_ext = ext.trim().trim_start_matches('.');
    let clean_ext = if clean_ext.is_empty() {
        "mp4"
    } else {
        clean_ext
    };

    let base = dir.join(format!("{stem}.{clean_ext}"));
    if !base.exists() {
        return base;
    }

    for n in 1..10_000u32 {
        let candidate = dir.join(format!("{stem} ({n}).{clean_ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }

    dir.join(format!("{stem}_copy.{clean_ext}"))
}

fn quality_bucket(height: u32) -> u32 {
    if height >= 2000 {
        2160
    } else if height >= 1350 {
        1440
    } else if height >= 1000 {
        1080
    } else if height >= 680 {
        720
    } else if height >= 450 {
        480
    } else if height >= 330 {
        360
    } else if height >= 220 {
        240
    } else if height >= 120 {
        144
    } else {
        height
    }
}

fn make_quality_label(height: u32, fps: Option<u32>) -> String {
    let base = match height {
        2160 => "2160p 4K".to_string(),
        1440 => "1440p 2K".to_string(),
        h => format!("{h}p"),
    };
    if let Some(f) = fps {
        if f >= 50 {
            return format!("{base} {f}fps");
        }
    }
    base
}

fn compute_button_label(is_live: bool, videos: &[VideoStreamOption]) -> String {
    if is_live {
        return "LIVE".to_string();
    }
    if videos.is_empty() {
        return "Tải YT".to_string();
    }
    if videos.iter().any(|v| v.is_4k) {
        return "Tải • 4K".to_string();
    }
    if let Some(best) = videos.last() {
        if best.height >= 720 {
            return format!("Tải • {}p", best.height);
        }
    }
    if let Some(lightest) = videos.first() {
        if lightest.size_bytes.is_some() {
            return format!("Tải {}", lightest.size_label);
        }
        return format!("Tải • {}p", lightest.height);
    }
    "Tải YT".to_string()
}

pub fn candidate_thumbnail_urls(video_id: &str, preferred: Option<&str>) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    if let Some(p) = preferred {
        let t = p.trim();
        if t.starts_with("https://") || t.starts_with("http://") {
            out.push((t.to_string(), "metadata"));
        }
    }
    out.push((
        format!("https://i.ytimg.com/vi/{video_id}/maxresdefault.jpg"),
        "1280x720 (HD)",
    ));
    out.push((
        format!("https://i.ytimg.com/vi/{video_id}/sddefault.jpg"),
        "640x480 (SD)",
    ));
    out.push((
        format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
        "480x360 (HQ)",
    ));
    out
}

pub fn is_valid_thumbnail_response(status_ok: bool, bytes_len: u64) -> bool {
    status_ok && bytes_len > THUMBNAIL_MIN_VALID_BYTES
}

pub async fn probe_thumbnail(
    client: &Client,
    video_id: &str,
    preferred: Option<ThumbnailInfo>,
) -> Option<ThumbnailInfo> {
    let pref_url = preferred.as_ref().map(|p| p.url.clone());
    let candidates = candidate_thumbnail_urls(video_id, pref_url.as_deref());

    for (url, qlabel) in candidates {
        let head_res = client
            .head(&url)
            .timeout(Duration::from_secs(4))
            .send()
            .await;

        let mut content_len: Option<u64> = None;
        let mut status_ok = false;

        if let Ok(resp) = head_res {
            status_ok = resp.status().is_success();
            content_len = resp
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| resp.content_length());
        }

        if status_ok && content_len.is_none() {
            if let Ok(get_resp) = client
                .get(&url)
                .header(reqwest::header::RANGE, "bytes=0-4095")
                .timeout(Duration::from_secs(4))
                .send()
                .await
            {
                if get_resp.status().is_success() || get_resp.status() == reqwest::StatusCode::PARTIAL_CONTENT {
                    status_ok = true;
                    content_len = get_resp
                        .headers()
                        .get(reqwest::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.rsplit('/').next())
                        .and_then(|n| n.parse::<u64>().ok())
                        .or_else(|| get_resp.content_length());
                }
            }
        }

        if let Some(len) = content_len {
            if is_valid_thumbnail_response(status_ok, len) {
                let (w, h, lbl) = if let Some(ref p) = preferred {
                    if p.url == url {
                        (p.width, p.height, p.quality_label.clone())
                    } else {
                        guess_thumb_dims(qlabel)
                    }
                } else {
                    guess_thumb_dims(qlabel)
                };
                return Some(ThumbnailInfo {
                    url,
                    width: w,
                    height: h,
                    size_bytes: Some(len),
                    quality_label: lbl,
                });
            }
        }
    }

    preferred
}

fn guess_thumb_dims(label: &str) -> (Option<u32>, Option<u32>, String) {
    if label.starts_with("1280x720") {
        (Some(1280), Some(720), "1280×720".to_string())
    } else if label.starts_with("640x480") {
        (Some(640), Some(480), "640×480".to_string())
    } else if label.starts_with("480x360") {
        (Some(480), Some(360), "480×360".to_string())
    } else {
        (None, None, "Gốc".to_string())
    }
}

fn parse_u64_field(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
        .or_else(|| value.as_str().and_then(|s| s.parse::<u64>().ok()))
}

fn parse_f64_field(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.parse::<f64>().ok()))
        .filter(|f| f.is_finite() && *f >= 0.0)
}

fn extract_best_thumbnail_from_ytdlp(val: &Value) -> Option<ThumbnailInfo> {
    if let Some(arr) = val.get("thumbnails").and_then(|v| v.as_array()) {
        let mut best: Option<(u64, u8, ThumbnailInfo)> = None;
        for item in arr {
            let Some(url) = item.get("url").and_then(|v| v.as_str()) else {
                continue;
            };
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                continue;
            }
            let w = item.get("width").and_then(parse_u64_field).unwrap_or(0) as u32;
            let h = item.get("height").and_then(parse_u64_field).unwrap_or(0) as u32;
            let area = w as u64 * h as u64;
            let is_jpg = if url.contains(".jpg") || url.contains(".jpeg") {
                1u8
            } else {
                0u8
            };
            let qlabel = if w > 0 && h > 0 {
                format!("{w}×{h}")
            } else {
                "Gốc".to_string()
            };
            let cand = ThumbnailInfo {
                url: url.to_string(),
                width: (w > 0).then_some(w),
                height: (h > 0).then_some(h),
                size_bytes: None,
                quality_label: qlabel,
            };
            let key = (area, is_jpg);
            if best.as_ref().map(|b| key > (b.0, b.1)).unwrap_or(true) {
                best = Some((key.0, key.1, cand));
            }
        }
        if let Some((_, _, info)) = best {
            return Some(info);
        }
    }
    val.get("thumbnail")
        .and_then(|v| v.as_str())
        .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
        .map(|u| ThumbnailInfo {
            url: u.to_string(),
            width: None,
            height: None,
            size_bytes: None,
            quality_label: "Gốc".to_string(),
        })
}

fn short_vcodec(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("avc1") || lower.starts_with("h264") {
        "H.264".to_string()
    } else if lower.starts_with("vp09") || lower.starts_with("vp9") {
        "VP9".to_string()
    } else if lower.starts_with("av01") || lower.starts_with("av1") {
        "AV1".to_string()
    } else if lower.starts_with("hev1") || lower.starts_with("hvc1") {
        "HEVC".to_string()
    } else {
        raw.split('.').next().unwrap_or(raw).to_ascii_uppercase()
    }
}

fn vcodec_is_h264(raw: &str) -> bool {
    let l = raw.to_ascii_lowercase();
    l.starts_with("avc1") || l.starts_with("h264")
}

#[derive(Clone)]
struct RawAudioTrack {
    format_id: String,
    ext: String,
    acodec: String,
    abr_kbps: u32,
    size_bytes: Option<u64>,
}

#[derive(Clone)]
struct RawVideoTrack {
    format_id: String,
    height: u32,
    fps: Option<u32>,
    vcodec: String,
    acodec: String,
    ext: String,
    tbr_kbps: u32,
    size_bytes: Option<u64>,
}

/// Parses `yt-dlp -J` JSON output into grouped Video (lowest → 4K), Full Audio,
/// live status, and Thumbnail metadata.
pub fn parse_ytdlp_json(raw: &str, video_id: &str, has_ffmpeg: bool) -> Result<VideoInfo, String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("JSON yt-dlp không hợp lệ: {e}"))?;

    let title = val
        .get("title")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("video_{video_id}"));
    let author = val
        .get("uploader")
        .or_else(|| val.get("channel"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let duration_secs = val.get("duration").and_then(parse_u64_field);
    let live_status = val
        .get("live_status")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let is_live = val.get("is_live").and_then(|v| v.as_bool()) == Some(true)
        || live_status.as_deref() == Some("is_live");

    let thumbnail = extract_best_thumbnail_from_ytdlp(&val);

    let mut audio_tracks: Vec<RawAudioTrack> = Vec::new();
    let mut video_tracks: Vec<RawVideoTrack> = Vec::new();

    if let Some(formats) = val.get("formats").and_then(|v| v.as_array()) {
        for f in formats {
            let Some(fmt_id) = f.get("format_id").and_then(|v| v.as_str()) else {
                continue;
            };
            let protocol = f
                .get("protocol")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            // Skip storyboard images
            let ext = f
                .get("ext")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "mhtml" || protocol.contains("mhtml") {
                continue;
            }
            let vcodec = f
                .get("vcodec")
                .and_then(|v| v.as_str())
                .unwrap_or("none")
                .to_string();
            let acodec = f
                .get("acodec")
                .and_then(|v| v.as_str())
                .unwrap_or("none")
                .to_string();
            let size_bytes = f
                .get("filesize")
                .and_then(parse_u64_field)
                .or_else(|| f.get("filesize_approx").and_then(parse_u64_field));

            let has_v = vcodec != "none" && !vcodec.is_empty();
            let has_a = acodec != "none" && !acodec.is_empty();

            if !has_v && has_a {
                let abr = f
                    .get("abr")
                    .or_else(|| f.get("tbr"))
                    .and_then(parse_f64_field)
                    .unwrap_or(0.0)
                    .round() as u32;
                audio_tracks.push(RawAudioTrack {
                    format_id: fmt_id.to_string(),
                    ext: if ext.is_empty() { "m4a".to_string() } else { ext },
                    acodec,
                    abr_kbps: abr,
                    size_bytes,
                });
            } else if has_v {
                let height = f.get("height").and_then(parse_u64_field).unwrap_or(0) as u32;
                if height == 0 {
                    continue;
                }
                let fps = f
                    .get("fps")
                    .and_then(parse_f64_field)
                    .filter(|x| *x > 0.0)
                    .map(|x| x.round() as u32);
                let tbr = f
                    .get("tbr")
                    .or_else(|| f.get("vbr"))
                    .and_then(parse_f64_field)
                    .unwrap_or(0.0)
                    .round() as u32;
                video_tracks.push(RawVideoTrack {
                    format_id: fmt_id.to_string(),
                    height,
                    fps,
                    vcodec,
                    acodec,
                    ext: if ext.is_empty() { "mp4".to_string() } else { ext },
                    tbr_kbps: tbr,
                    size_bytes,
                });
            }
        }
    }

    // Best Opus/WebM audio & best M4A/AAC audio (never settle for 64k when higher exists)
    let best_opus = audio_tracks
        .iter()
        .filter(|a| {
            a.ext == "webm"
                || a.acodec.to_ascii_lowercase().contains("opus")
                || a.acodec.to_ascii_lowercase().contains("vorbis")
        })
        .max_by_key(|a| (a.abr_kbps, a.size_bytes.unwrap_or(0)))
        .cloned();

    let best_m4a = audio_tracks
        .iter()
        .filter(|a| a.ext == "m4a" || a.acodec.to_ascii_lowercase().contains("mp4a"))
        .max_by_key(|a| (a.abr_kbps, a.size_bytes.unwrap_or(0)))
        .cloned();

    let best_any_audio = audio_tracks
        .iter()
        .max_by_key(|a| (a.abr_kbps, a.size_bytes.unwrap_or(0)))
        .cloned();

    let mut audio_streams: Vec<AudioStreamOption> = Vec::new();
    if let Some(ref op) = best_opus {
        let sz = if is_live { None } else { op.size_bytes };
        let sz_lbl = if is_live {
            "stream".to_string()
        } else {
            format_size(sz)
        };
        let label = if op.abr_kbps > 0 {
            format!("Audio gốc cao nhất (Opus {} kbps)", op.abr_kbps)
        } else {
            "Audio gốc cao nhất (Opus/WebM)".to_string()
        };
        audio_streams.push(AudioStreamOption {
            id: format!("audio-opus-{}", op.format_id),
            format_selector: format!("{}/ba[ext=webm]/ba", op.format_id),
            label,
            ext: "webm".to_string(),
            abr_kbps: (op.abr_kbps > 0).then_some(op.abr_kbps),
            needs_ffmpeg: false,
            convert_mp3: false,
            size_bytes: sz,
            size_label: sz_lbl,
            direct_url: None,
            user_agent: None,
            use_ytdlp: true,
        });
    }
    if let Some(ref m4) = best_m4a {
        let sz = if is_live { None } else { m4.size_bytes };
        let sz_lbl = if is_live {
            "stream".to_string()
        } else {
            format_size(sz)
        };
        let label = if m4.abr_kbps > 0 {
            format!("M4A chất lượng cao nhất (AAC {} kbps)", m4.abr_kbps)
        } else {
            "M4A chất lượng cao nhất (AAC)".to_string()
        };
        audio_streams.push(AudioStreamOption {
            id: format!("audio-m4a-{}", m4.format_id),
            format_selector: format!("{}/ba[ext=m4a]/ba", m4.format_id),
            label,
            ext: "m4a".to_string(),
            abr_kbps: (m4.abr_kbps > 0).then_some(m4.abr_kbps),
            needs_ffmpeg: false,
            convert_mp3: false,
            size_bytes: sz,
            size_label: sz_lbl,
            direct_url: None,
            user_agent: None,
            use_ytdlp: true,
        });
    }
    if audio_streams.is_empty() {
        if let Some(ref any_a) = best_any_audio {
            let sz = if is_live { None } else { any_a.size_bytes };
            audio_streams.push(AudioStreamOption {
                id: format!("audio-best-{}", any_a.format_id),
                format_selector: format!("{}/ba", any_a.format_id),
                label: format!("Audio cao nhất ({} kbps)", any_a.abr_kbps),
                ext: any_a.ext.clone(),
                abr_kbps: (any_a.abr_kbps > 0).then_some(any_a.abr_kbps),
                needs_ffmpeg: false,
                convert_mp3: false,
                size_bytes: sz,
                size_label: if is_live {
                    "stream".to_string()
                } else {
                    format_size(sz)
                },
                direct_url: None,
                user_agent: None,
                use_ytdlp: true,
            });
        }
    }
    // Always offer MP3 320 kbps (requires ffmpeg)
    let est_mp3 = if is_live {
        None
    } else {
        duration_secs.map(|d| d.saturating_mul(40_000)) // 320 kbps = 40 KB/s
    };
    audio_streams.push(AudioStreamOption {
        id: "audio-mp3-320".to_string(),
        format_selector: "ba/b".to_string(),
        label: if has_ffmpeg {
            "MP3 320 kbps".to_string()
        } else {
            "MP3 320 kbps (cần FFmpeg)".to_string()
        },
        ext: "mp3".to_string(),
        abr_kbps: Some(320),
        needs_ffmpeg: true,
        convert_mp3: true,
        size_bytes: est_mp3,
        size_label: if is_live {
            "stream".to_string()
        } else {
            format_size(est_mp3)
        },
        direct_url: None,
        user_agent: None,
        use_ytdlp: true,
    });

    // Group video streams by resolution bucket
    let mut grouped: BTreeMap<u32, Vec<&RawVideoTrack>> = BTreeMap::new();
    for vt in &video_tracks {
        grouped.entry(quality_bucket(vt.height)).or_default().push(vt);
    }

    let mut video_streams: Vec<VideoStreamOption> = Vec::new();
    for (bucket_h, candidates) in grouped {
        // Choose best candidate for this resolution:
        // Prefer 60fps if available, then Windows-friendly H.264 (avc1) over vp9/av01,
        // then progressive (no merge needed) when codec/height tie, then higher bitrate.
        let picked = candidates
            .into_iter()
            .max_by_key(|v| {
                let high_fps = if v.fps.unwrap_or(0) >= 50 { 1u8 } else { 0u8 };
                let h264 = if vcodec_is_h264(&v.vcodec) { 1u8 } else { 0u8 };
                let muxed = if v.acodec != "none" && !v.acodec.is_empty() {
                    1u8
                } else {
                    0u8
                };
                // At >= 1080p, adaptive is expected; still prefer H.264 when available
                (high_fps, h264, if has_ffmpeg { 0u8 } else { muxed }, v.tbr_kbps)
            });
        let Some(v) = picked else {
            continue;
        };

        let is_muxed = v.acodec != "none" && !v.acodec.is_empty();
        let (selector, out_ext, needs_merge, est_size) = if is_muxed {
            let sz = if is_live { None } else { v.size_bytes };
            (
                v.format_id.clone(),
                if v.ext == "webm" { "mkv" } else { "mp4" },
                false,
                sz,
            )
        } else {
            let is_h264 = vcodec_is_h264(&v.vcodec);
            let pair_audio = if is_h264 {
                best_m4a.as_ref().or(best_any_audio.as_ref())
            } else {
                best_opus.as_ref().or(best_m4a.as_ref()).or(best_any_audio.as_ref())
            };
            let audio_id = pair_audio.map(|a| a.format_id.as_str()).unwrap_or("ba");
            let ext_out = if is_h264 || (v.ext == "mp4" && pair_audio.map(|a| a.ext == "m4a").unwrap_or(false)) {
                "mp4"
            } else {
                "mkv"
            };
            let sz = if is_live {
                None
            } else {
                match (v.size_bytes, pair_audio.and_then(|a| a.size_bytes)) {
                    (Some(vs), Some(aus)) => Some(vs.saturating_add(aus)),
                    (Some(vs), None) => Some(vs),
                    _ => None,
                }
            };
            (
                format!(
                    "{}+{audio_id}/bv*[height<={bucket_h}]+ba/b[height<={bucket_h}]",
                    v.format_id
                ),
                ext_out,
                true,
                sz,
            )
        };

        let size_label = if is_live {
            "stream".to_string()
        } else if est_size.is_some() {
            format_size(est_size)
        } else {
            "stream".to_string()
        };

        video_streams.push(VideoStreamOption {
            id: format!("ytdlp-v-{bucket_h}-{}", v.format_id),
            format_selector: selector,
            height: bucket_h,
            fps: v.fps,
            quality_label: make_quality_label(bucket_h, v.fps),
            vcodec: short_vcodec(&v.vcodec),
            ext: out_ext.to_string(),
            needs_merge,
            needs_ffmpeg: needs_merge,
            is_lightest: false,
            is_4k: bucket_h >= 2160,
            size_bytes: est_size,
            size_label,
            direct_url: None,
            user_agent: None,
            use_ytdlp: true,
        });
    }

    // Already sorted ascending by height thanks to BTreeMap
    if let Some(first) = video_streams.first_mut() {
        first.is_lightest = true;
    }

    let note = if is_live {
        Some("Đang phát trực tiếp (LIVE). Dung lượng không xác định trước.".to_string())
    } else if !has_ffmpeg && video_streams.iter().any(|v| v.needs_ffmpeg) {
        Some("Thiếu ffmpeg.exe để ghép các bản 480p–4K và chuyển MP3.".to_string())
    } else {
        None
    };

    let button_label = compute_button_label(is_live, &video_streams);

    Ok(VideoInfo {
        video_id: video_id.to_string(),
        title,
        author,
        duration_secs,
        is_live,
        live_status,
        video_streams,
        audio_streams,
        thumbnail,
        source: "yt-dlp".to_string(),
        note,
        ytdlp_available: true,
        ffmpeg_available: has_ffmpeg,
        button_label,
    })
}

fn client_payload(profile: &ClientProfile, video_id: &str) -> Value {
    let client_obj = match profile.name {
        "ANDROID" => json!({
            "clientName": "ANDROID",
            "clientVersion": profile.client_version,
            "androidSdkVersion": 34,
            "hl": "vi",
            "gl": "VN"
        }),
        "IOS" => json!({
            "clientName": "IOS",
            "clientVersion": profile.client_version,
            "deviceModel": "iPhone16,2",
            "hl": "vi",
            "gl": "VN"
        }),
        _ => json!({
            "clientName": "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
            "clientVersion": profile.client_version,
            "hl": "vi",
            "gl": "VN"
        }),
    };

    if profile.name == "TVHTML5_SIMPLY_EMBEDDED_PLAYER" {
        json!({
            "videoId": video_id,
            "context": {
                "client": client_obj,
                "thirdParty": { "embedUrl": "https://www.youtube.com/" }
            },
            "contentCheckOk": true,
            "racyCheckOk": true
        })
    } else {
        json!({
            "videoId": video_id,
            "context": { "client": client_obj },
            "contentCheckOk": true,
            "racyCheckOk": true
        })
    }
}

fn parse_ext_from_mime(mime: &str) -> String {
    let main_part = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match main_part.as_str() {
        "video/mp4" => "mp4".to_string(),
        "video/webm" => "webm".to_string(),
        "video/3gpp" => "3gp".to_string(),
        "audio/mp4" => "m4a".to_string(),
        "audio/webm" => "webm".to_string(),
        _ if main_part.starts_with("audio/") => "m4a".to_string(),
        _ => "mp4".to_string(),
    }
}

fn parse_codec_from_mime(mime: &str) -> String {
    if let Some(pos) = mime.find("codecs=") {
        let rest = &mime[pos + 7..];
        let unq = rest.trim_start_matches(['"', '\'']);
        let end = unq.find(['"', '\'', ',']).unwrap_or(unq.len());
        short_vcodec(&unq[..end])
    } else {
        "H.264".to_string()
    }
}

async fn fill_missing_content_lengths(client: &Client, urls: &mut [(Option<u64>, String, String)]) {
    let futures: Vec<_> = urls
        .iter()
        .enumerate()
        .filter(|(_, (sz, u, _))| sz.is_none() && !u.is_empty())
        .map(|(idx, (_, u, ua))| {
            let client = client.clone();
            let u = u.clone();
            let ua = ua.clone();
            async move {
                let res = client
                    .head(&u)
                    .header("User-Agent", ua)
                    .timeout(Duration::from_secs(4))
                    .send()
                    .await;
                let len = match res {
                    Ok(resp) if resp.status().is_success() => resp
                        .headers()
                        .get(reqwest::header::CONTENT_LENGTH)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok())
                        .or_else(|| resp.content_length()),
                    _ => None,
                };
                (idx, len)
            }
        })
        .collect();

    if futures.is_empty() {
        return;
    }
    for (idx, len) in join_all(futures).await {
        if let Some(b) = len {
            if b > 0 {
                urls[idx].0 = Some(b);
            }
        }
    }
}

async fn fetch_oembed_meta(client: &Client, video_id: &str) -> (Option<String>, Option<String>) {
    let url = format!("{OEMBED_ENDPOINT}?url=https://www.youtube.com/watch?v={video_id}&format=json");
    let Ok(resp) = client
        .get(&url)
        .timeout(Duration::from_secs(4))
        .send()
        .await
    else {
        return (None, None);
    };
    if !resp.status().is_success() {
        return (None, None);
    }
    let Ok(val) = resp.json::<Value>().await else {
        return (None, None);
    };
    (
        val.get("title").and_then(|v| v.as_str()).map(ToOwned::to_owned),
        val.get("author_name")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned),
    )
}

pub fn build_ytdlp_probe_args(url: &str) -> Vec<String> {
    vec![
        "-J".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
        "--".to_string(),
        url.to_string(),
    ]
}

async fn probe_via_ytdlp_cli(
    ytdlp_path: &Path,
    video_id: &str,
    has_ffmpeg: bool,
    cancel: CancellationToken,
) -> Result<VideoInfo, String> {
    let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
    let args = build_ytdlp_probe_args(&watch_url);
    let mut cmd = Command::new(ytdlp_path);
    cmd.args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let child = cmd
        .spawn()
        .map_err(|e| format!("Không chạy được yt-dlp.exe: {e}"))?;
    let pid = child.id();

    let fut = child.wait_with_output();
    let output = tokio::select! {
        _ = cancel.cancelled() => {
            if let Some(p) = pid {
                kill_process_tree(p).await;
            }
            return Err("Đã hủy quét video.".to_string());
        }
        res = tokio::time::timeout(Duration::from_secs(25), fut) => {
            match res {
                Ok(Ok(o)) => o,
                Ok(Err(e)) => return Err(format!("Lỗi chạy yt-dlp: {e}")),
                Err(_) => {
                    if let Some(p) = pid {
                        kill_process_tree(p).await;
                    }
                    return Err("yt-dlp quá thời gian chờ (25s).".to_string());
                }
            }
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("yt-dlp thất bại");
        return Err(msg.trim().to_string());
    }

    let raw_json = String::from_utf8_lossy(&output.stdout);
    parse_ytdlp_json(&raw_json, video_id, has_ffmpeg)
}

pub async fn probe_video_hybrid(
    client: &Client,
    video_id: &str,
    tools: &ToolPaths,
    cache: &ProbeCache,
    cancel: CancellationToken,
) -> VideoInfo {
    let cache_key = format!(
        "{video_id}|{}|{}",
        tools.ytdlp.is_some() as u8,
        tools.ffmpeg.is_some() as u8
    );
    if let Ok(g) = cache.lock() {
        if let Some(hit) = g.get(&cache_key) {
            return hit.clone();
        }
    }

    let has_ytdlp = tools.ytdlp.is_some();
    let has_ffmpeg = tools.ffmpeg.is_some();

    let mut ytdlp_err = None;
    if let Some(ref ytdlp) = tools.ytdlp {
        match probe_via_ytdlp_cli(ytdlp, video_id, has_ffmpeg, cancel.clone()).await {
            Ok(mut info) => {
                // Verify thumbnail in background fallback only if missing or unverified
                if let Some(th) = probe_thumbnail(client, video_id, info.thumbnail.clone()).await {
                    info.thumbnail = Some(th);
                }
                if let Ok(mut g) = cache.lock() {
                    g.insert(cache_key, info.clone());
                }
                return info;
            }
            Err(e) => {
                ytdlp_err = Some(e);
            }
        }
    }

    // Fallback: pure-Rust InnerTube (progressive + adaptive inspection)
    let mut fallback_title = String::new();
    let mut fallback_author = String::new();
    let mut fallback_duration = None;
    let mut is_live = false;
    let mut last_reason = ytdlp_err.unwrap_or_default();
    let mut video_streams: Vec<VideoStreamOption> = Vec::new();
    let mut audio_streams: Vec<AudioStreamOption> = Vec::new();
    let mut adaptive_video_max_h: u32 = 0;
    let mut source_name = "innertube".to_string();

    for profile in CLIENT_PROFILES {
        let body = client_payload(profile, video_id);
        let resp = tokio::select! {
            _ = cancel.cancelled() => break,
            r = client
                .post(INNERTUBE_ENDPOINT)
                .header("User-Agent", profile.user_agent)
                .header("X-YouTube-Client-Name", profile.client_name_header)
                .header("X-YouTube-Client-Version", profile.client_version)
                .header("Content-Type", "application/json")
                .timeout(Duration::from_secs(12))
                .json(&body)
                .send() => r,
        };

        let Ok(resp) = resp else {
            last_reason = "Lỗi kết nối tới YouTube".to_string();
            continue;
        };
        if !resp.status().is_success() {
            last_reason = format!("InnerTube HTTP {}", resp.status().as_u16());
            continue;
        }
        let Ok(json) = resp.json::<Value>().await else {
            last_reason = "Phản hồi InnerTube không hợp lệ".to_string();
            continue;
        };

        if let Some(details) = json.get("videoDetails") {
            if fallback_title.is_empty() {
                if let Some(t) = details.get("title").and_then(|v| v.as_str()) {
                    fallback_title = t.to_string();
                }
            }
            if fallback_author.is_empty() {
                if let Some(a) = details.get("author").and_then(|v| v.as_str()) {
                    fallback_author = a.to_string();
                }
            }
            if fallback_duration.is_none() {
                fallback_duration = details.get("lengthSeconds").and_then(parse_u64_field);
            }
            if details.get("isLive").and_then(|v| v.as_bool()) == Some(true) {
                is_live = true;
            }
        }

        let status = json
            .pointer("/playabilityStatus/status")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if status != "OK" {
            let reason = json
                .pointer("/playabilityStatus/reason")
                .and_then(|v| v.as_str())
                .unwrap_or(status);
            if !reason.is_empty() {
                last_reason = reason.to_string();
            }
            continue;
        }

        let mut head_items: Vec<(Option<u64>, String, String)> = Vec::new();
        let mut found_prog: Vec<VideoStreamOption> = Vec::new();
        let mut found_audio: Vec<AudioStreamOption> = Vec::new();

        if let Some(formats) = json.pointer("/streamingData/formats").and_then(|v| v.as_array()) {
            for item in formats {
                if item.get("signatureCipher").is_some() || item.get("cipher").is_some() {
                    continue;
                }
                let Some(url) = item.get("url").and_then(|v| v.as_str()) else {
                    continue;
                };
                let itag = item.get("itag").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let mime_raw = item.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
                if !mime_raw.starts_with("video/") {
                    continue;
                }
                let ext = parse_ext_from_mime(mime_raw);
                let height = item.get("height").and_then(parse_u64_field).unwrap_or(360) as u32;
                let fps = item.get("fps").and_then(parse_u64_field).map(|x| x as u32);
                let sz = item.get("contentLength").and_then(parse_u64_field);
                head_items.push((sz, url.to_string(), profile.user_agent.to_string()));
                found_prog.push(VideoStreamOption {
                    id: format!("itag-{itag}"),
                    format_selector: itag.to_string(),
                    height,
                    fps,
                    quality_label: make_quality_label(height, fps),
                    vcodec: parse_codec_from_mime(mime_raw),
                    ext,
                    needs_merge: false,
                    needs_ffmpeg: false,
                    is_lightest: false,
                    is_4k: height >= 2160,
                    size_bytes: sz,
                    size_label: format_size(sz),
                    direct_url: Some(url.to_string()),
                    user_agent: Some(profile.user_agent.to_string()),
                    use_ytdlp: false,
                });
            }
        }

        if let Some(adaptive) = json
            .pointer("/streamingData/adaptiveFormats")
            .and_then(|v| v.as_array())
        {
            for item in adaptive {
                let mime_raw = item.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
                if mime_raw.starts_with("video/") {
                    let h = item.get("height").and_then(parse_u64_field).unwrap_or(0) as u32;
                    adaptive_video_max_h = adaptive_video_max_h.max(h);
                    continue;
                }
                if !mime_raw.starts_with("audio/") {
                    continue;
                }
                if item.get("signatureCipher").is_some() || item.get("cipher").is_some() {
                    continue;
                }
                let Some(url) = item.get("url").and_then(|v| v.as_str()) else {
                    continue;
                };
                let itag = item.get("itag").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let ext = parse_ext_from_mime(mime_raw);
                let bitrate = item
                    .get("averageBitrate")
                    .and_then(parse_u64_field)
                    .or_else(|| item.get("bitrate").and_then(parse_u64_field))
                    .unwrap_or(0);
                let abr_kbps = (bitrate / 1000) as u32;
                let sz = item.get("contentLength").and_then(parse_u64_field);
                found_audio.push(AudioStreamOption {
                    id: format!("itag-a-{itag}"),
                    format_selector: itag.to_string(),
                    label: if abr_kbps > 0 {
                        format!("Audio {} kbps ({})", abr_kbps, ext.to_ascii_uppercase())
                    } else {
                        format!("Audio ({})", ext.to_ascii_uppercase())
                    },
                    ext,
                    abr_kbps: (abr_kbps > 0).then_some(abr_kbps),
                    needs_ffmpeg: false,
                    convert_mp3: false,
                    size_bytes: sz,
                    size_label: format_size(sz),
                    direct_url: Some(url.to_string()),
                    user_agent: Some(profile.user_agent.to_string()),
                    use_ytdlp: false,
                });
            }
        }

        if !found_prog.is_empty() {
            fill_missing_content_lengths(client, &mut head_items).await;
            for (v, (sz, _, _)) in found_prog.iter_mut().zip(head_items.into_iter()) {
                v.size_bytes = sz;
                v.size_label = if is_live {
                    "stream".to_string()
                } else {
                    format_size(sz)
                };
            }
            found_prog.sort_by_key(|v| (v.height, v.size_bytes.unwrap_or(u64::MAX)));
            if let Some(first) = found_prog.first_mut() {
                first.is_lightest = true;
            }
            video_streams = found_prog;
            source_name = profile.name.to_string();
        }

        if !found_audio.is_empty() {
            found_audio.sort_by_key(|a| std::cmp::Reverse(a.abr_kbps.unwrap_or(0)));
            let mut best_by_ext: Vec<AudioStreamOption> = Vec::new();
            for ext_key in ["webm", "m4a"] {
                if let Some(a) = found_audio.iter().find(|x| x.ext == ext_key) {
                    best_by_ext.push(a.clone());
                }
            }
            if best_by_ext.is_empty() {
                best_by_ext.push(found_audio[0].clone());
            }
            audio_streams = best_by_ext;
        }

        if !video_streams.is_empty() {
            break;
        }
    }

    if fallback_title.is_empty() {
        let (t, a) = fetch_oembed_meta(client, video_id).await;
        if let Some(t) = t {
            fallback_title = t;
        }
        if fallback_author.is_empty() {
            if let Some(a) = a {
                fallback_author = a;
            }
        }
    }

    let title = if fallback_title.is_empty() {
        format!("video_{video_id}")
    } else {
        fallback_title
    };

    let thumbnail = probe_thumbnail(client, video_id, None).await;

    // CRITICAL FIX: Never pretend audio-only 64 kbps is a complete video probe!
    let note = if video_streams.is_empty() {
        if !has_ytdlp || !has_ffmpeg {
            if adaptive_video_max_h >= 480 {
                Some(format!(
                    "Thiếu yt-dlp/ffmpeg để lấy 480p–4K (phát hiện video tới {adaptive_video_max_h}p)."
                ))
            } else {
                Some("Thiếu yt-dlp/ffmpeg để lấy 480p–4K.".to_string())
            }
        } else if !last_reason.is_empty() {
            Some(format!("Không lấy được luồng video trực tiếp ({last_reason})."))
        } else {
            Some("Không lấy được luồng video trực tiếp.".to_string())
        }
    } else if !has_ytdlp || !has_ffmpeg {
        Some("Thiếu yt-dlp/ffmpeg để lấy 480p–4K".to_string())
    } else {
        None
    };

    let button_label = compute_button_label(is_live, &video_streams);
    let info = VideoInfo {
        video_id: video_id.to_string(),
        title,
        author: fallback_author,
        duration_secs: fallback_duration,
        is_live,
        live_status: is_live.then(|| "is_live".to_string()),
        video_streams,
        audio_streams,
        thumbnail,
        source: if last_reason.is_empty() {
            source_name
        } else {
            "innertube".to_string()
        },
        note,
        ytdlp_available: has_ytdlp,
        ffmpeg_available: has_ffmpeg,
        button_label,
    };

    if !info.video_streams.is_empty() {
        if let Ok(mut g) = cache.lock() {
            g.insert(cache_key, info.clone());
        }
    }
    info
}

pub async fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill.exe");
        cmd.args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.status().await;
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

async fn cleanup_partial_files(out_dir: &Path, stem: &str) {
    let Ok(mut rd) = tokio::fs::read_dir(out_dir).await else {
        return;
    };
    while let Ok(Some(entry)) = rd.next_line_or_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(stem)
            && (name.ends_with(".part")
                || name.ends_with(".ytdl")
                || name.contains(".part-Frag")
                || name.contains(".temp.")
                || name.contains(".f"))
        {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}

trait ReadDirCompat {
    async fn next_line_or_entry(&mut self) -> std::io::Result<Option<tokio::fs::DirEntry>>;
}

impl ReadDirCompat for tokio::fs::ReadDir {
    async fn next_line_or_entry(&mut self) -> std::io::Result<Option<tokio::fs::DirEntry>> {
        self.next_entry().await
    }
}

pub fn parse_ytdlp_default_progress(line: &str) -> Option<(Option<f32>, Option<f64>, Option<String>)> {
    let t = line.trim();
    if !t.starts_with("[download]") {
        return None;
    }
    let rest = t.strip_prefix("[download]")?.trim();
    let pct_end = rest.find('%')?;
    let pct_val = rest[..pct_end].trim().parse::<f32>().ok()?;
    let pct = pct_val.clamp(0.0, 100.0);

    let speed_bps = rest.find(" at ").and_then(|idx| {
        let s = rest[idx + 4..].trim();
        let token = s.split_whitespace().next()?;
        parse_human_speed_bps(token)
    });

    let eta = rest.find(" ETA ").map(|idx| {
        rest[idx + 5..]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string()
    }).filter(|s| !s.is_empty() && s != "Unknown");

    Some((Some(pct), speed_bps, eta))
}

fn parse_human_speed_bps(tok: &str) -> Option<f64> {
    let clean = tok.trim_end_matches("/s");
    let split = clean
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(clean.len());
    let num = clean[..split].parse::<f64>().ok()?;
    let unit = clean[split..].trim();
    let mult = match unit {
        "B" => 1.0,
        "KiB" | "KB" | "kB" => 1024.0,
        "MiB" | "MB" => 1_048_576.0,
        "GiB" | "GB" => 1_073_741_824.0,
        _ => return None,
    };
    Some(num * mult)
}

fn calc_percent(downloaded: u64, total: Option<u64>) -> Option<f32> {
    total
        .filter(|&t| t > 0)
        .map(|t| ((downloaded as f64 / t as f64) * 100.0).clamp(0.0, 100.0) as f32)
}

#[allow(clippy::too_many_arguments)]
pub async fn download_video_or_audio<F>(
    client: &Client,
    tools: &ToolPaths,
    video_id: &str,
    title: &str,
    kind: &str,
    stream_id: &str,
    format_selector: &str,
    ext: &str,
    size_hint: Option<u64>,
    direct_url: Option<&str>,
    user_agent: Option<&str>,
    use_ytdlp: bool,
    convert_mp3: bool,
    out_dir: &Path,
    cancel: CancellationToken,
    mut on_progress: F,
) where
    F: FnMut(DownloadProgress) + Send,
{
    let out_dir = out_dir.to_path_buf();
    if let Err(err) = tokio::fs::create_dir_all(&out_dir).await {
        on_progress(DownloadProgress {
            video_id: video_id.to_string(),
            stream_id: stream_id.to_string(),
            kind: kind.to_string(),
            state: "error".to_string(),
            downloaded_bytes: 0,
            total_bytes: size_hint,
            percent: None,
            speed_bps: None,
            eta: None,
            file_path: None,
            message: Some(format!("Không tạo được thư mục tải về: {err}")),
        });
        return;
    }

    if use_ytdlp {
        let Some(ref ytdlp) = tools.ytdlp else {
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "error".to_string(),
                downloaded_bytes: 0,
                total_bytes: size_hint,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some("Thiếu yt-dlp.exe. Bấm 'Cài công cụ tải 4K' để cài.".to_string()),
            });
            return;
        };
        download_via_ytdlp_cli(
            ytdlp,
            tools.ffmpeg.as_deref(),
            &out_dir,
            video_id,
            title,
            kind,
            stream_id,
            format_selector,
            ext,
            size_hint,
            convert_mp3,
            cancel,
            &mut on_progress,
        )
        .await;
        return;
    }

    let Some(url) = direct_url else {
        on_progress(DownloadProgress {
            video_id: video_id.to_string(),
            stream_id: stream_id.to_string(),
            kind: kind.to_string(),
            state: "error".to_string(),
            downloaded_bytes: 0,
            total_bytes: size_hint,
            percent: None,
            speed_bps: None,
            eta: None,
            file_path: None,
            message: Some("Thiếu đường dẫn luồng tải.".to_string()),
        });
        return;
    };

    let req = client
        .get(url)
        .header("User-Agent", user_agent.unwrap_or(ANDROID_UA));

    let resp = tokio::select! {
        _ = cancel.cancelled() => {
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "cancelled".to_string(),
                downloaded_bytes: 0,
                total_bytes: size_hint,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some("Đã hủy tải.".to_string()),
            });
            return;
        }
        r = req.send() => r,
    };

    let resp = match resp {
        Ok(r) => r,
        Err(err) => {
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "error".to_string(),
                downloaded_bytes: 0,
                total_bytes: size_hint,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some(format!("Lỗi tải luồng: {err}")),
            });
            return;
        }
    };

    if !resp.status().is_success() {
        let code = resp.status().as_u16();
        if (code == 403 || code == 410) && tools.ytdlp.is_some() {
            if let Some(ref ytdlp) = tools.ytdlp {
                download_via_ytdlp_cli(
                    ytdlp,
                    tools.ffmpeg.as_deref(),
                    &out_dir,
                    video_id,
                    title,
                    kind,
                    stream_id,
                    "18/worst[ext=mp4]/worst",
                    ext,
                    size_hint,
                    false,
                    cancel,
                    &mut on_progress,
                )
                .await;
                return;
            }
        }
        on_progress(DownloadProgress {
            video_id: video_id.to_string(),
            stream_id: stream_id.to_string(),
            kind: kind.to_string(),
            state: "error".to_string(),
            downloaded_bytes: 0,
            total_bytes: size_hint,
            percent: None,
            speed_bps: None,
            eta: None,
            file_path: None,
            message: Some(format!("YouTube trả HTTP {code}.")),
        });
        return;
    }

    let total_bytes = resp.content_length().or(size_hint);
    let stem = sanitize_filename(title);
    let final_path = unique_output_path(&out_dir, &stem, ext);
    let part_path = PathBuf::from(format!("{}.part", final_path.display()));

    let mut file = match tokio::fs::File::create(&part_path).await {
        Ok(f) => f,
        Err(err) => {
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "error".to_string(),
                downloaded_bytes: 0,
                total_bytes,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some(format!("Không tạo được tệp tạm: {err}")),
            });
            return;
        }
    };

    let mut body_stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let started = Instant::now();
    let mut last_emit = Instant::now()
        .checked_sub(PROGRESS_THROTTLE)
        .unwrap_or_else(Instant::now);

    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                on_progress(DownloadProgress {
                    video_id: video_id.to_string(),
                    stream_id: stream_id.to_string(),
                    kind: kind.to_string(),
                    state: "cancelled".to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                    percent: calc_percent(downloaded, total_bytes),
                    speed_bps: None,
                    eta: None,
                    file_path: None,
                    message: Some("Đã hủy tải.".to_string()),
                });
                return;
            }
            chunk = body_stream.next() => chunk,
        };
        match next {
            Some(Ok(bytes)) => {
                if let Err(err) = file.write_all(&bytes).await {
                    drop(file);
                    let _ = tokio::fs::remove_file(&part_path).await;
                    on_progress(DownloadProgress {
                        video_id: video_id.to_string(),
                        stream_id: stream_id.to_string(),
                        kind: kind.to_string(),
                        state: "error".to_string(),
                        downloaded_bytes: downloaded,
                        total_bytes,
                        percent: calc_percent(downloaded, total_bytes),
                        speed_bps: None,
                        eta: None,
                        file_path: None,
                        message: Some(format!("Lỗi ghi tệp: {err}")),
                    });
                    return;
                }
                downloaded = downloaded.saturating_add(bytes.len() as u64);
                if last_emit.elapsed() >= PROGRESS_THROTTLE {
                    let elapsed = started.elapsed().as_secs_f64().max(0.001);
                    on_progress(DownloadProgress {
                        video_id: video_id.to_string(),
                        stream_id: stream_id.to_string(),
                        kind: kind.to_string(),
                        state: "downloading".to_string(),
                        downloaded_bytes: downloaded,
                        total_bytes,
                        percent: calc_percent(downloaded, total_bytes),
                        speed_bps: Some(downloaded as f64 / elapsed),
                        eta: None,
                        file_path: None,
                        message: None,
                    });
                    last_emit = Instant::now();
                }
            }
            Some(Err(err)) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                on_progress(DownloadProgress {
                    video_id: video_id.to_string(),
                    stream_id: stream_id.to_string(),
                    kind: kind.to_string(),
                    state: "error".to_string(),
                    downloaded_bytes: downloaded,
                    total_bytes,
                    percent: calc_percent(downloaded, total_bytes),
                    speed_bps: None,
                    eta: None,
                    file_path: None,
                    message: Some(format!("Kết nối gián đoạn: {err}")),
                });
                return;
            }
            None => break,
        }
    }

    let _ = file.flush().await;
    drop(file);
    if let Err(err) = tokio::fs::rename(&part_path, &final_path).await {
        let _ = tokio::fs::remove_file(&part_path).await;
        on_progress(DownloadProgress {
            video_id: video_id.to_string(),
            stream_id: stream_id.to_string(),
            kind: kind.to_string(),
            state: "error".to_string(),
            downloaded_bytes: downloaded,
            total_bytes,
            percent: calc_percent(downloaded, total_bytes),
            speed_bps: None,
            eta: None,
            file_path: None,
            message: Some(format!("Không thể lưu tệp đích: {err}")),
        });
        return;
    }

    match verify_downloaded_file(Some(&final_path)) {
        Ok((verified_path, actual_size)) => {
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "done".to_string(),
                downloaded_bytes: actual_size,
                total_bytes: Some(actual_size),
                percent: Some(100.0),
                speed_bps: None,
                eta: None,
                file_path: Some(verified_path.to_string_lossy().into_owned()),
                message: Some("Tải hoàn tất.".to_string()),
            });
        }
        Err(err) => {
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "error".to_string(),
                downloaded_bytes: downloaded,
                total_bytes,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some(err),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_ytdlp_download_args(
    ffmpeg_path: Option<&Path>,
    out_dir: &Path,
    stem: &str,
    kind: &str,
    format_selector: &str,
    convert_mp3: bool,
    watch_url: &str,
) -> Vec<std::ffi::OsString> {
    use std::ffi::OsString;
    let mut args: Vec<OsString> = vec![
        "--no-playlist".into(),
        "--no-simulate".into(),
        "--progress".into(),
        "--newline".into(),
        "--windows-filenames".into(),
        "-P".into(),
        out_dir.as_os_str().to_os_string(),
    ];
    if let Some(ff) = ffmpeg_path {
        if let Some(ff_dir) = ff.parent() {
            args.push("--ffmpeg-location".into());
            args.push(ff_dir.as_os_str().to_os_string());
        }
    }
    if convert_mp3 {
        args.extend([
            "-f".into(),
            "ba/b".into(),
            "-x".into(),
            "--audio-format".into(),
            "mp3".into(),
            "--audio-quality".into(),
            "320K".into(),
        ]);
    } else {
        args.push("-f".into());
        args.push(format_selector.into());
        if kind == "video" && ffmpeg_path.is_some() {
            args.push("--merge-output-format".into());
            args.push("mp4".into());
        }
    }
    args.extend([
        "--print".into(),
        "after_move:filepath".into(),
        "-o".into(),
        format!("{stem}.%(ext)s").into(),
        "--".into(),
        watch_url.into(),
    ]);
    args
}

pub fn parse_after_move_filepath(line: &str, out_dir: &Path) -> Option<PathBuf> {
    let t = line.trim().trim_matches('"');
    if t.is_empty()
        || t.starts_with('[')
        || t.starts_with("WARNING:")
        || t.starts_with("ERROR:")
        || t.starts_with("Deleting original file")
    {
        return None;
    }
    let raw = t.strip_prefix("FINAL_PATH:").map(str::trim).unwrap_or(t);
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    let p = Path::new(raw);
    let is_abs_win = raw.len() >= 3
        && raw.as_bytes()[0].is_ascii_alphabetic()
        && raw.as_bytes()[1] == b':'
        && (raw.as_bytes()[2] == b'\\' || raw.as_bytes()[2] == b'/');
    if is_abs_win || raw.starts_with(r"\\") || p.is_absolute() {
        Some(p.to_path_buf())
    } else if raw.contains('.') && !raw.starts_with('-') {
        Some(out_dir.join(p))
    } else {
        None
    }
}

pub fn verify_downloaded_file(candidate: Option<&Path>) -> Result<(PathBuf, u64), String> {
    let Some(path) = candidate else {
        return Err("yt-dlp báo hoàn tất nhưng không trả về đường dẫn tệp (after_move:filepath).".to_string());
    };
    let clean = crate::shell_io::normalize_shell_path(path)?;
    let meta = std::fs::metadata(&clean)
        .map_err(|e| format!("Không đọc được tệp đã tải ({}): {e}", clean.display()))?;
    if !meta.is_file() {
        return Err(format!("Đường dẫn tải về không phải tệp: {}", clean.display()));
    }
    let len = meta.len();
    if len == 0 {
        return Err(format!("Tệp tải về bị rỗng (0 bytes): {}", clean.display()));
    }
    Ok((clean, len))
}

#[allow(clippy::too_many_arguments)]
async fn download_via_ytdlp_cli<F>(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    out_dir: &Path,
    video_id: &str,
    title: &str,
    kind: &str,
    stream_id: &str,
    format_selector: &str,
    _ext: &str,
    size_hint: Option<u64>,
    convert_mp3: bool,
    cancel: CancellationToken,
    on_progress: &mut F,
) where
    F: FnMut(DownloadProgress) + Send,
{
    let stem = sanitize_filename(title);
    let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
    let args = build_ytdlp_download_args(
        ffmpeg_path,
        out_dir,
        &stem,
        kind,
        format_selector,
        convert_mp3,
        &watch_url,
    );

    let mut cmd = Command::new(ytdlp_path);
    cmd.args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "error".to_string(),
                downloaded_bytes: 0,
                total_bytes: size_hint,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some(format!("Không chạy được yt-dlp.exe: {err}")),
            });
            return;
        }
    };
    let pid = child.id();

    let stderr_task = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            let mut recent: Vec<String> = Vec::new();
            while let Ok(Some(line)) = lines.next_line().await {
                let t = line.trim();
                if !t.is_empty() {
                    if recent.len() >= 4 {
                        recent.remove(0);
                    }
                    recent.push(t.to_string());
                }
            }
            recent.join(" | ")
        })
    });

    let mut stdout_lines = child.stdout.take().map(|s| BufReader::new(s).lines());
    let mut final_path: Option<PathBuf> = None;
    let mut last_emit = Instant::now()
        .checked_sub(PROGRESS_THROTTLE)
        .unwrap_or_else(Instant::now);

    if let Some(lines) = stdout_lines.as_mut() {
        loop {
            let next = tokio::select! {
                _ = cancel.cancelled() => {
                    if let Some(p) = pid {
                        kill_process_tree(p).await;
                    }
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    cleanup_partial_files(out_dir, &stem).await;
                    on_progress(DownloadProgress {
                        video_id: video_id.to_string(),
                        stream_id: stream_id.to_string(),
                        kind: kind.to_string(),
                        state: "cancelled".to_string(),
                        downloaded_bytes: 0,
                        total_bytes: size_hint,
                        percent: None,
                        speed_bps: None,
                        eta: None,
                        file_path: None,
                        message: Some("Đã hủy tải và dọn tệp tạm.".to_string()),
                    });
                    return;
                }
                res = lines.next_line() => res,
            };

            match next {
                Ok(Some(line)) => {
                    let t = line.trim();
                    if let Some(parsed) = parse_after_move_filepath(t, out_dir) {
                        final_path = Some(parsed);
                    } else if t.starts_with("[Merger]") || t.starts_with("[ExtractAudio]") {
                        on_progress(DownloadProgress {
                            video_id: video_id.to_string(),
                            stream_id: stream_id.to_string(),
                            kind: kind.to_string(),
                            state: "downloading".to_string(),
                            downloaded_bytes: 0,
                            total_bytes: size_hint,
                            percent: Some(99.0),
                            speed_bps: None,
                            eta: None,
                            file_path: None,
                            message: Some("Đang ghép tệp...".to_string()),
                        });
                    } else if let Some((pct, spd, eta)) = parse_ytdlp_default_progress(t) {
                        if last_emit.elapsed() >= PROGRESS_THROTTLE {
                            let dl_est = match (pct, size_hint) {
                                (Some(p), Some(tot)) => ((p as f64 / 100.0) * tot as f64) as u64,
                                _ => 0,
                            };
                            on_progress(DownloadProgress {
                                video_id: video_id.to_string(),
                                stream_id: stream_id.to_string(),
                                kind: kind.to_string(),
                                state: "downloading".to_string(),
                                downloaded_bytes: dl_est,
                                total_bytes: size_hint,
                                percent: pct,
                                speed_bps: spd,
                                eta,
                                file_path: None,
                                message: None,
                            });
                            last_emit = Instant::now();
                        }
                    }
                }
                Ok(None) | Err(_) => break,
            }
        }
    }

    let status = tokio::select! {
        _ = cancel.cancelled() => {
            if let Some(p) = pid {
                kill_process_tree(p).await;
            }
            let _ = child.kill().await;
            let _ = child.wait().await;
            cleanup_partial_files(out_dir, &stem).await;
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "cancelled".to_string(),
                downloaded_bytes: 0,
                total_bytes: size_hint,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some("Đã hủy tải và dọn tệp tạm.".to_string()),
            });
            return;
        }
        s = child.wait() => s,
    };

    let last_stderr = match stderr_task {
        Some(h) => h.await.unwrap_or_default(),
        None => String::new(),
    };

    match status {
        Ok(exit) if exit.success() => match verify_downloaded_file(final_path.as_deref()) {
            Ok((verified, final_size)) => {
                on_progress(DownloadProgress {
                    video_id: video_id.to_string(),
                    stream_id: stream_id.to_string(),
                    kind: kind.to_string(),
                    state: "done".to_string(),
                    downloaded_bytes: final_size,
                    total_bytes: Some(final_size),
                    percent: Some(100.0),
                    speed_bps: None,
                    eta: None,
                    file_path: Some(verified.to_string_lossy().into_owned()),
                    message: Some("Tải hoàn tất.".to_string()),
                });
            }
            Err(err) => {
                let detail = if last_stderr.is_empty() {
                    err
                } else {
                    format!("{err} | stderr: {last_stderr}")
                };
                on_progress(DownloadProgress {
                    video_id: video_id.to_string(),
                    stream_id: stream_id.to_string(),
                    kind: kind.to_string(),
                    state: "error".to_string(),
                    downloaded_bytes: 0,
                    total_bytes: size_hint,
                    percent: None,
                    speed_bps: None,
                    eta: None,
                    file_path: None,
                    message: Some(detail),
                });
            }
        },
        _ => {
            cleanup_partial_files(out_dir, &stem).await;
            let msg = if last_stderr.is_empty() {
                "yt-dlp không thể tải định dạng này.".to_string()
            } else {
                format!("yt-dlp lỗi: {last_stderr}")
            };
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: stream_id.to_string(),
                kind: kind.to_string(),
                state: "error".to_string(),
                downloaded_bytes: 0,
                total_bytes: size_hint,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some(msg),
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn download_thumbnail_to_dir<F>(
    client: &Client,
    video_id: &str,
    title: &str,
    thumb_url: &str,
    out_dir: &Path,
    as_png: bool,
    ffmpeg_path: Option<&Path>,
    cancel: CancellationToken,
    mut on_progress: F,
) where
    F: FnMut(DownloadProgress) + Send,
{
    let _ = tokio::fs::create_dir_all(out_dir).await;
    let stem = format!("{}_thumbnail", sanitize_filename(title));
    let jpg_path = unique_output_path(out_dir, &stem, "jpg");

    let resp = tokio::select! {
        _ = cancel.cancelled() => {
            on_progress(DownloadProgress {
                video_id: video_id.to_string(),
                stream_id: "thumbnail".to_string(),
                kind: "thumbnail".to_string(),
                state: "cancelled".to_string(),
                downloaded_bytes: 0,
                total_bytes: None,
                percent: None,
                speed_bps: None,
                eta: None,
                file_path: None,
                message: Some("Đã hủy tải ảnh.".to_string()),
            });
            return;
        }
        r = client.get(thumb_url).timeout(Duration::from_secs(15)).send() => r,
    };

    let Ok(resp) = resp else {
        on_progress(DownloadProgress {
            video_id: video_id.to_string(),
            stream_id: "thumbnail".to_string(),
            kind: "thumbnail".to_string(),
            state: "error".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: None,
            speed_bps: None,
            eta: None,
            file_path: None,
            message: Some("Lỗi kết nối khi tải thumbnail.".to_string()),
        });
        return;
    };

    let status_ok = resp.status().is_success();
    let Ok(bytes) = resp.bytes().await else {
        on_progress(DownloadProgress {
            video_id: video_id.to_string(),
            stream_id: "thumbnail".to_string(),
            kind: "thumbnail".to_string(),
            state: "error".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: None,
            speed_bps: None,
            eta: None,
            file_path: None,
            message: Some("Không đọc được dữ liệu thumbnail.".to_string()),
        });
        return;
    };

    if !is_valid_thumbnail_response(status_ok, bytes.len() as u64) {
        on_progress(DownloadProgress {
            video_id: video_id.to_string(),
            stream_id: "thumbnail".to_string(),
            kind: "thumbnail".to_string(),
            state: "error".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: None,
            speed_bps: None,
            eta: None,
            file_path: None,
            message: Some("Thumbnail không hợp lệ hoặc quá nhỏ.".to_string()),
        });
        return;
    }

    if let Err(err) = tokio::fs::write(&jpg_path, &bytes).await {
        on_progress(DownloadProgress {
            video_id: video_id.to_string(),
            stream_id: "thumbnail".to_string(),
            kind: "thumbnail".to_string(),
            state: "error".to_string(),
            downloaded_bytes: 0,
            total_bytes: None,
            percent: None,
            speed_bps: None,
            eta: None,
            file_path: None,
            message: Some(format!("Lỗi lưu thumbnail: {err}")),
        });
        return;
    }

    if as_png {
        if let Some(ff) = ffmpeg_path {
            let png_path = unique_output_path(out_dir, &stem, "png");
            let mut cmd = Command::new(ff);
            cmd.args(["-y", "-i"])
                .arg(&jpg_path)
                .arg(&png_path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            if cmd.status().await.map(|s| s.success()).unwrap_or(false) && png_path.exists() {
                let _ = tokio::fs::remove_file(&jpg_path).await;
                let sz = std::fs::metadata(&png_path).map(|m| m.len()).unwrap_or(0);
                on_progress(DownloadProgress {
                    video_id: video_id.to_string(),
                    stream_id: "thumbnail-png".to_string(),
                    kind: "thumbnail".to_string(),
                    state: "done".to_string(),
                    downloaded_bytes: sz,
                    total_bytes: Some(sz),
                    percent: Some(100.0),
                    speed_bps: None,
                    eta: None,
                    file_path: Some(png_path.to_string_lossy().into_owned()),
                    message: Some("Đã lưu thumbnail PNG.".to_string()),
                });
                return;
            }
        }
    }

    let sz = bytes.len() as u64;
    on_progress(DownloadProgress {
        video_id: video_id.to_string(),
        stream_id: "thumbnail".to_string(),
        kind: "thumbnail".to_string(),
        state: "done".to_string(),
        downloaded_bytes: sz,
        total_bytes: Some(sz),
        percent: Some(100.0),
        speed_bps: None,
        eta: None,
        file_path: Some(jpg_path.to_string_lossy().into_owned()),
        message: Some(if as_png && ffmpeg_path.is_none() {
            "Đã lưu JPG (thiếu FFmpeg để chuyển PNG).".to_string()
        } else {
            "Đã lưu thumbnail.".to_string()
        }),
    });
}

async fn verify_exe_version(exe: &Path, arg: &str) -> bool {
    let mut cmd = Command::new(exe);
    cmd.arg(arg)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.status().await.map(|s| s.success()).unwrap_or(false)
}

async fn download_url_to_file<F>(
    client: &Client,
    url: &str,
    dest: &Path,
    label: &str,
    cancel: &CancellationToken,
    on_progress: &mut F,
) -> Result<(), String>
where
    F: FnMut(ToolInstallProgress) + Send,
{
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(300))
        .send()
        .await
        .map_err(|e| format!("Lỗi tải {label}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Máy chủ trả HTTP {} khi tải {label}", resp.status().as_u16()));
    }
    let total = resp.content_length();
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|e| format!("Không tạo tệp {label}: {e}"))?;
    let mut stream = resp.bytes_stream();
    let mut got: u64 = 0;
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_millis(200))
        .unwrap_or_else(Instant::now);

    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => {
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
                return Err("Đã hủy cài đặt công cụ.".to_string());
            }
            c = stream.next() => c,
        };
        match next {
            Some(Ok(chunk)) => {
                file.write_all(&chunk)
                    .await
                    .map_err(|e| format!("Lỗi ghi {label}: {e}"))?;
                got = got.saturating_add(chunk.len() as u64);
                if last_emit.elapsed() >= Duration::from_millis(200) {
                    on_progress(ToolInstallProgress {
                        state: "installing".to_string(),
                        percent: calc_percent(got, total),
                        message: format!(
                            "Đang tải {label}: {}",
                            format_size(Some(got))
                        ),
                        ytdlp_path: None,
                        ffmpeg_path: None,
                    });
                    last_emit = Instant::now();
                }
            }
            Some(Err(e)) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
                return Err(format!("Mạng gián đoạn khi tải {label}: {e}"));
            }
            None => break,
        }
    }
    let _ = file.flush().await;
    drop(file);
    tokio::fs::rename(&part, dest)
        .await
        .map_err(|e| format!("Không lưu được {label}: {e}"))?;
    Ok(())
}

fn find_file_recursive(root: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                if n.eq_ignore_ascii_case(target_name) {
                    return Some(p);
                }
            }
        } else if p.is_dir() {
            if let Some(found) = find_file_recursive(&p, target_name) {
                return Some(found);
            }
        }
    }
    None
}

/// User-triggered installer for `yt-dlp.exe` and (only if missing) `ffmpeg.exe`.
/// Never runs automatically on startup.
pub async fn install_tools<F>(
    client: &Client,
    target_dir: &Path,
    existing: &ToolPaths,
    cancel: CancellationToken,
    mut on_progress: F,
) where
    F: FnMut(ToolInstallProgress) + Send,
{
    if let Err(e) = tokio::fs::create_dir_all(target_dir).await {
        on_progress(ToolInstallProgress {
            state: "error".to_string(),
            percent: None,
            message: format!("Không tạo được thư mục công cụ: {e}"),
            ytdlp_path: None,
            ffmpeg_path: None,
        });
        return;
    }

    let mut installed_ytdlp = existing.ytdlp.clone();
    let mut installed_ffmpeg = existing.ffmpeg.clone();

    if installed_ytdlp.is_none() {
        let ytdlp_dest = target_dir.join("yt-dlp.exe");
        on_progress(ToolInstallProgress {
            state: "installing".to_string(),
            percent: Some(5.0),
            message: "Đang tải yt-dlp.exe từ GitHub chính thức...".to_string(),
            ytdlp_path: None,
            ffmpeg_path: None,
        });
        if let Err(e) =
            download_url_to_file(client, YTDLP_RELEASE_URL, &ytdlp_dest, "yt-dlp.exe", &cancel, &mut on_progress).await
        {
            on_progress(ToolInstallProgress {
                state: "error".to_string(),
                percent: None,
                message: e,
                ytdlp_path: None,
                ffmpeg_path: installed_ffmpeg.as_ref().map(|p| p.to_string_lossy().into_owned()),
            });
            return;
        }
        if !verify_exe_version(&ytdlp_dest, "--version").await {
            on_progress(ToolInstallProgress {
                state: "error".to_string(),
                percent: None,
                message: "yt-dlp.exe tải về không chạy được (--version lỗi).".to_string(),
                ytdlp_path: None,
                ffmpeg_path: installed_ffmpeg.as_ref().map(|p| p.to_string_lossy().into_owned()),
            });
            return;
        }
        installed_ytdlp = Some(ytdlp_dest);
    }

    if installed_ffmpeg.is_none() {
        let zip_dest = target_dir.join("ffmpeg_tmp.zip");
        let extract_dir = target_dir.join("ffmpeg_tmp_extract");
        on_progress(ToolInstallProgress {
            state: "installing".to_string(),
            percent: Some(50.0),
            message: "Đang tải FFmpeg static cho Windows...".to_string(),
            ytdlp_path: installed_ytdlp.as_ref().map(|p| p.to_string_lossy().into_owned()),
            ffmpeg_path: None,
        });
        if let Err(e) =
            download_url_to_file(client, FFMPEG_RELEASE_URL, &zip_dest, "ffmpeg.zip", &cancel, &mut on_progress).await
        {
            on_progress(ToolInstallProgress {
                state: "error".to_string(),
                percent: None,
                message: e,
                ytdlp_path: installed_ytdlp.as_ref().map(|p| p.to_string_lossy().into_owned()),
                ffmpeg_path: None,
            });
            return;
        }

        let _ = tokio::fs::remove_dir_all(&extract_dir).await;
        let _ = tokio::fs::create_dir_all(&extract_dir).await;

        on_progress(ToolInstallProgress {
            state: "installing".to_string(),
            percent: Some(90.0),
            message: "Đang giải nén ffmpeg.exe...".to_string(),
            ytdlp_path: installed_ytdlp.as_ref().map(|p| p.to_string_lossy().into_owned()),
            ffmpeg_path: None,
        });

        let mut tar_cmd = Command::new("tar.exe");
        tar_cmd
            .args(["-xf"])
            .arg(&zip_dest)
            .arg("-C")
            .arg(&extract_dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        tar_cmd.creation_flags(CREATE_NO_WINDOW);
        let tar_ok = tar_cmd.status().await.map(|s| s.success()).unwrap_or(false);

        if !tar_ok {
            let mut ps_cmd = Command::new("powershell.exe");
            let ps_script = format!(
                "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
                zip_dest.display().to_string().replace('\'', "''"),
                extract_dir.display().to_string().replace('\'', "''")
            );
            ps_cmd
                .args(["-NoProfile", "-Command", &ps_script])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            #[cfg(windows)]
            ps_cmd.creation_flags(CREATE_NO_WINDOW);
            let _ = ps_cmd.status().await;
        }

        let ff_dest = target_dir.join("ffmpeg.exe");
        if let Some(found) = find_file_recursive(&extract_dir, "ffmpeg.exe") {
            let _ = tokio::fs::copy(&found, &ff_dest).await;
        }
        let _ = tokio::fs::remove_file(&zip_dest).await;
        let _ = tokio::fs::remove_dir_all(&extract_dir).await;

        if !ff_dest.is_file() || !verify_exe_version(&ff_dest, "-version").await {
            on_progress(ToolInstallProgress {
                state: "error".to_string(),
                percent: None,
                message: "Không giải nén hoặc xác minh được ffmpeg.exe.".to_string(),
                ytdlp_path: installed_ytdlp.as_ref().map(|p| p.to_string_lossy().into_owned()),
                ffmpeg_path: None,
            });
            return;
        }
        installed_ffmpeg = Some(ff_dest);
    }

    on_progress(ToolInstallProgress {
        state: "done".to_string(),
        percent: Some(100.0),
        message: "Đã cài xong công cụ tải 4K (yt-dlp + FFmpeg).".to_string(),
        ytdlp_path: installed_ytdlp.as_ref().map(|p| p.to_string_lossy().into_owned()),
        ffmpeg_path: installed_ffmpeg.as_ref().map(|p| p.to_string_lossy().into_owned()),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_video_id_standard_and_edge_cases() {
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?list=PL123&v=dQw4w9WgXcQ&t=90s#frag"),
            Some("dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            extract_video_id("https://m.youtube.com/watch?v=AbC-_123456&feature=share"),
            Some("AbC-_123456".to_string())
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/shorts/9bZkp7q19f0?si=xyz"),
            Some("9bZkp7q19f0".to_string())
        );
        assert_eq!(
            extract_video_id("https://youtu.be/jNQXAC9IVRw?si=abc&t=12"),
            Some("jNQXAC9IVRw".to_string())
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/embed/jNQXAC9IVRw"),
            Some("jNQXAC9IVRw".to_string())
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/live/jNQXAC9IVRw"),
            Some("jNQXAC9IVRw".to_string())
        );
        assert_eq!(
            extract_video_id("https://notyoutube.com/watch?v=dQw4w9WgXcQ"),
            None
        );
        assert_eq!(
            extract_video_id("https://youtube.com.evil.com/watch?v=dQw4w9WgXcQ"),
            None
        );
        assert_eq!(extract_video_id("https://www.google.com/search?q=rust"), None);
        assert_eq!(extract_video_id("https://www.youtube.com/watch?v=short"), None);
        assert_eq!(extract_video_id("https://youtu.be/"), None);
    }

    #[test]
    fn sanitize_filename_handles_windows_rules() {
        assert_eq!(
            sanitize_filename("Video: Rust <>/\\|?* \"2026\" ... "),
            "Video Rust 2026"
        );
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_filename("   ...  "), "youtube_video");
        assert_eq!(sanitize_filename(""), "youtube_video");

        let long_vi = "Hướng dẫn lập trình Rust siêu nhẹ trên Windows 11 không tốn bộ nhớ RAM và chạy rất mượt mà trên mọi máy tính cá nhân đời cũ";
        let out = sanitize_filename(long_vi);
        assert!(out.chars().count() <= MAX_FILENAME_CHARS);
        assert!(!out.ends_with(' '));
        assert!(!out.ends_with('.'));
    }

    #[test]
    fn parse_ytdlp_json_groups_144p_to_4k_60fps_and_full_audio() {
        let sample = json!({
            "id": "aqz-KE-bpKQ",
            "title": "Big Buck Bunny 4K",
            "uploader": "Blender",
            "duration": 600,
            "is_live": false,
            "live_status": "not_live",
            "thumbnails": [
                { "url": "https://i.ytimg.com/vi/aqz-KE-bpKQ/hqdefault.jpg", "width": 480, "height": 360 },
                { "url": "https://i.ytimg.com/vi/aqz-KE-bpKQ/maxresdefault.jpg", "width": 1280, "height": 720 }
            ],
            "formats": [
                { "format_id": "139", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.5", "abr": 48, "filesize": 3_600_000 },
                { "format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "abr": 128, "filesize": 9_600_000 },
                { "format_id": "251", "ext": "webm", "vcodec": "none", "acodec": "opus", "abr": 160, "filesize": 12_000_000 },
                { "format_id": "160", "ext": "mp4", "vcodec": "avc1.4d400c", "acodec": "none", "height": 144, "fps": 30, "tbr": 120, "filesize": 5_000_000 },
                { "format_id": "18", "ext": "mp4", "vcodec": "avc1.42001E", "acodec": "mp4a.40.2", "height": 360, "fps": 30, "tbr": 500, "filesize": 30_000_000 },
                { "format_id": "135", "ext": "mp4", "vcodec": "avc1.4d401f", "acodec": "none", "height": 480, "fps": 30, "tbr": 900, "filesize": 60_000_000 },
                { "format_id": "298", "ext": "mp4", "vcodec": "avc1.4d4020", "acodec": "none", "height": 720, "fps": 60, "tbr": 2200, "filesize": 150_000_000 },
                { "format_id": "299", "ext": "mp4", "vcodec": "avc1.64002a", "acodec": "none", "height": 1080, "fps": 60, "tbr": 4200, "filesize": 280_000_000 },
                { "format_id": "308", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 1440, "fps": 60, "tbr": 9000, "filesize": 600_000_000 },
                { "format_id": "315", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 2160, "fps": 60, "tbr": 18000, "filesize": 1_200_000_000 }
            ]
        })
        .to_string();

        let info = parse_ytdlp_json(&sample, "aqz-KE-bpKQ", true).unwrap();
        assert!(!info.is_live);
        assert_eq!(info.button_label, "Tải • 4K");
        let heights: Vec<u32> = info.video_streams.iter().map(|v| v.height).collect();
        assert_eq!(heights, vec![144, 360, 480, 720, 1080, 1440, 2160]);
        assert!(info.video_streams[0].is_lightest);
        assert!(!info.video_streams[1].needs_merge); // itag 18 progressive
        assert_eq!(info.video_streams[4].quality_label, "1080p 60fps");
        assert_eq!(info.video_streams[4].ext, "mp4");
        assert_eq!(info.video_streams[4].size_bytes, Some(280_000_000 + 9_600_000));
        assert!(info.video_streams[6].is_4k);
        assert_eq!(info.video_streams[6].quality_label, "2160p 4K 60fps");
        assert_eq!(info.video_streams[6].ext, "mkv");
        assert_eq!(
            info.video_streams[6].size_bytes,
            Some(1_200_000_000 + 12_000_000)
        );

        // Full audio picks 160 kbps Opus and 128 kbps M4A (NOT 48/64 kbps!)
        assert_eq!(info.audio_streams.len(), 3);
        assert_eq!(info.audio_streams[0].abr_kbps, Some(160));
        assert_eq!(info.audio_streams[1].abr_kbps, Some(128));
        assert!(info.audio_streams[2].convert_mp3);
        assert_eq!(
            info.thumbnail.unwrap().url,
            "https://i.ytimg.com/vi/aqz-KE-bpKQ/maxresdefault.jpg"
        );
    }

    #[test]
    fn parse_ytdlp_json_detects_live_stream() {
        let live_json = json!({
            "id": "live1234567",
            "title": "Live Coding Rust",
            "uploader": "Dev",
            "is_live": true,
            "live_status": "is_live",
            "formats": [
                { "format_id": "95", "ext": "mp4", "vcodec": "avc1", "acodec": "mp4a", "height": 720, "fps": 30 },
                { "format_id": "96", "ext": "mp4", "vcodec": "avc1", "acodec": "mp4a", "height": 1080, "fps": 30 }
            ]
        })
        .to_string();

        let info = parse_ytdlp_json(&live_json, "live1234567", true).unwrap();
        assert!(info.is_live);
        assert_eq!(info.button_label, "LIVE");
        assert_eq!(info.video_streams[0].size_label, "stream");
        assert_eq!(info.video_streams[1].size_label, "stream");
    }

    #[test]
    fn thumbnail_fallback_order_and_min_bytes_guard() {
        let cands = candidate_thumbnail_urls("aqz-KE-bpKQ", None);
        assert_eq!(
            cands.iter().map(|(u, _)| u.as_str()).collect::<Vec<_>>(),
            vec![
                "https://i.ytimg.com/vi/aqz-KE-bpKQ/maxresdefault.jpg",
                "https://i.ytimg.com/vi/aqz-KE-bpKQ/sddefault.jpg",
                "https://i.ytimg.com/vi/aqz-KE-bpKQ/hqdefault.jpg",
            ]
        );
        assert!(!is_valid_thumbnail_response(false, 50_000));
        assert!(!is_valid_thumbnail_response(true, 1024));
        assert!(!is_valid_thumbnail_response(true, 2048));
        assert!(is_valid_thumbnail_response(true, 2049));
    }

    #[test]
    fn ytdlp_args_guard_url_with_double_dash_against_flag_injection() {
        let evil_url = "--exec=calc.exe";
        let probe_args = build_ytdlp_probe_args(evil_url);
        let sep_pos = probe_args.iter().position(|a| a == "--").unwrap();
        assert_eq!(probe_args[sep_pos + 1], evil_url);

        let dl_args = build_ytdlp_download_args(
            Some(Path::new(r"C:\tools\ffmpeg.exe")),
            Path::new(r"D:\Videos\video đã cắt"),
            "clip thử 6",
            "video",
            "18/worst",
            false,
            evil_url,
        );
        let strs: Vec<String> = dl_args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let d_pos = strs.iter().position(|a| a == "--").unwrap();
        assert_eq!(strs[d_pos + 1], evil_url);
        assert!(strs.contains(&"--windows-filenames".to_string()));
        assert!(strs.contains(&"-P".to_string()));
        assert!(strs.contains(&"--merge-output-format".to_string()));
        assert!(strs.contains(&"mp4".to_string()));
        assert!(strs.contains(&"after_move:filepath".to_string()));
    }

    #[test]
    fn parse_after_move_filepath_handles_vietnamese_and_skips_status_lines() {
        let out_dir = Path::new(r"D:\Videos\video đã cắt");
        assert_eq!(parse_after_move_filepath("[download] 100% of 5.2MiB", out_dir), None);
        assert_eq!(parse_after_move_filepath("[Merger] Merging formats", out_dir), None);
        assert_eq!(parse_after_move_filepath("WARNING: something", out_dir), None);
        assert_eq!(
            parse_after_move_filepath(r"D:\Videos\video đã cắt\clip thử 6.mp4", out_dir),
            Some(PathBuf::from(r"D:\Videos\video đã cắt\clip thử 6.mp4"))
        );
        assert_eq!(
            parse_after_move_filepath(r#"FINAL_PATH:D:\Videos\video đã cắt\clip 6.mp4"#, out_dir),
            Some(PathBuf::from(r"D:\Videos\video đã cắt\clip 6.mp4"))
        );
        assert_eq!(
            parse_after_move_filepath("clip 6.mp4", out_dir),
            Some(out_dir.join("clip 6.mp4"))
        );
    }

    #[test]
    fn verify_downloaded_file_rejects_missing_and_empty_files() {
        assert!(verify_downloaded_file(None).is_err());
        let base = std::env::temp_dir()
            .join(format!("chromerust-yt-verify-{}", std::process::id()))
            .join("video đã cắt");
        let _ = std::fs::remove_dir_all(base.parent().unwrap());
        std::fs::create_dir_all(&base).unwrap();

        let missing = base.join("missing.mp4");
        assert!(verify_downloaded_file(Some(&missing)).is_err());

        let empty = base.join("empty.mp4");
        std::fs::write(&empty, b"").unwrap();
        assert!(verify_downloaded_file(Some(&empty)).is_err());

        let valid = base.join("clip thử 6.mp4");
        std::fs::write(&valid, b"mp4data").unwrap();
        let (path, sz) = verify_downloaded_file(Some(&valid)).unwrap();
        assert_eq!(path, valid);
        assert_eq!(sz, 7);

        let _ = std::fs::remove_dir_all(base.parent().unwrap());
    }
}
