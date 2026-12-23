#![allow(dead_code)] // pure physics/layout helpers are reused across unit tests and opt-in Dock configs

//! macOS-style Dock motion engine, portable configuration (`%LOCALAPPDATA%\WinRust\dock.json`),
//! sub-pixel magnification layout, click-through hit testing, and micro-interaction state.
//!
//! Pure math & state live here, decoupled from rendering so every physics and hit-test invariant
//! is unit-testable on any run. Animation runs strictly event-driven: once `is_settled()` returns
//! `true`, the bar stops its frame timer (zero idle CPU).

use std::cell::RefCell;
use std::f32::consts::PI;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub const DEFAULT_BASE_ICON_SIZE: f32 = 42.0;
pub const DEFAULT_MAX_SCALE: f32 = 1.45;
pub const HARD_MAX_SCALE: f32 = 1.75;
pub const DEFAULT_EFFECT_RADIUS: f32 = 2.3;
pub const DEFAULT_SPACING: f32 = 8.0;
pub const FLOATING_BOTTOM_GAP: f32 = 8.0;
pub const PILL_PAD_X: f32 = 12.0;
pub const PILL_CORNER_RADIUS: f32 = 16.0;
pub const DRAG_THRESHOLD_PX: f32 = 5.0;
pub const TOOLTIP_DELAY_MS: u64 = 180;
pub const TOOLTIP_FADE_MS: f32 = 120.0;
pub const MENU_ANIM_MS: f32 = 130.0;
pub const GENIE_LITE_MS: f32 = 180.0;
pub const LAUNCH_BOUNCE_MAX_S: f32 = 4.0;
pub const LAUNCH_BOUNCE_PERIOD_S: f32 = 0.56;
pub const ATTENTION_BOUNCE_PERIOD_S: f32 = 0.52;
pub const MAX_DT_S: f32 = 0.05;
const SUBSTEP_S: f32 = 1.0 / 240.0;
const SETTLE_POS_EPS: f32 = 0.001;
const SETTLE_VEL_EPS: f32 = 0.01;

/// Portable Dock configuration loaded from `%LOCALAPPDATA%\WinRust\dock.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct DockConfig {
    pub magnification_enabled: bool,
    pub base_icon_size: f32,
    pub max_scale: f32,
    pub effect_radius: f32,
    pub spacing: f32,
    pub auto_hide: bool,
    pub reduced_motion: bool,
    pub minimize_effect: String, // "genie_lite" | "none"
    pub show_utilities: bool,
    pub liquid_gpu: bool, // opt-in WGPU rust-glass (false keeps topbar RAM low)
    pub pinned_order: Vec<String>,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            magnification_enabled: true,
            base_icon_size: DEFAULT_BASE_ICON_SIZE,
            max_scale: DEFAULT_MAX_SCALE,
            effect_radius: DEFAULT_EFFECT_RADIUS,
            spacing: DEFAULT_SPACING,
            auto_hide: false,
            reduced_motion: false,
            minimize_effect: "genie_lite".to_string(),
            show_utilities: true,
            liquid_gpu: false,
            pinned_order: Vec::new(),
        }
    }
}

impl DockConfig {
    pub fn clamp_in_place(&mut self) {
        if !self.base_icon_size.is_finite() {
            self.base_icon_size = DEFAULT_BASE_ICON_SIZE;
        }
        self.base_icon_size = self.base_icon_size.clamp(24.0, 64.0);
        if !self.max_scale.is_finite() {
            self.max_scale = DEFAULT_MAX_SCALE;
        }
        self.max_scale = self.max_scale.clamp(1.0, HARD_MAX_SCALE);
        if !self.effect_radius.is_finite() {
            self.effect_radius = DEFAULT_EFFECT_RADIUS;
        }
        self.effect_radius = self.effect_radius.clamp(1.0, 4.0);
        if !self.spacing.is_finite() {
            self.spacing = DEFAULT_SPACING;
        }
        self.spacing = self.spacing.clamp(2.0, 24.0);
        if self.minimize_effect != "genie_lite" && self.minimize_effect != "none" {
            self.minimize_effect = "genie_lite".to_string();
        }
        if self.pinned_order.len() > 128 {
            self.pinned_order.truncate(128);
        }
    }

    pub fn to_json(&self) -> String {
        let mut s = String::with_capacity(384);
        s.push_str("{\n");
        s.push_str(&format!("  \"magnification_enabled\": {},\n", self.magnification_enabled));
        s.push_str(&format!("  \"base_icon_size\": {:.1},\n", self.base_icon_size));
        s.push_str(&format!("  \"max_scale\": {:.2},\n", self.max_scale));
        s.push_str(&format!("  \"effect_radius\": {:.2},\n", self.effect_radius));
        s.push_str(&format!("  \"spacing\": {:.1},\n", self.spacing));
        s.push_str(&format!("  \"auto_hide\": {},\n", self.auto_hide));
        s.push_str(&format!("  \"reduced_motion\": {},\n", self.reduced_motion));
        s.push_str(&format!("  \"minimize_effect\": \"{}\",\n", json_escape(&self.minimize_effect)));
        s.push_str(&format!("  \"show_utilities\": {},\n", self.show_utilities));
        s.push_str(&format!("  \"liquid_gpu\": {},\n", self.liquid_gpu));
        s.push_str("  \"pinned_order\": [");
        for (i, item) in self.pinned_order.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            s.push('"');
            s.push_str(&json_escape(item));
            s.push('"');
        }
        s.push_str("]\n}\n");
        s
    }

    pub fn from_json(input: &str) -> Self {
        let mut cfg = Self::default();
        let Some(body) = strip_object_braces(input.trim()) else {
            return cfg;
        };
        for (k, v) in parse_json_fields(body) {
            match k.as_str() {
                "magnification_enabled" => {
                    if let Some(b) = parse_bool(v) {
                        cfg.magnification_enabled = b;
                    }
                }
                "base_icon_size" => {
                    if let Ok(n) = v.trim().parse::<f32>() {
                        cfg.base_icon_size = n;
                    }
                }
                "max_scale" => {
                    if let Ok(n) = v.trim().parse::<f32>() {
                        cfg.max_scale = n;
                    }
                }
                "effect_radius" => {
                    if let Ok(n) = v.trim().parse::<f32>() {
                        cfg.effect_radius = n;
                    }
                }
                "spacing" => {
                    if let Ok(n) = v.trim().parse::<f32>() {
                        cfg.spacing = n;
                    }
                }
                "auto_hide" => {
                    if let Some(b) = parse_bool(v) {
                        cfg.auto_hide = b;
                    }
                }
                "reduced_motion" => {
                    if let Some(b) = parse_bool(v) {
                        cfg.reduced_motion = b;
                    }
                }
                "minimize_effect" => {
                    if let Some(s) = parse_string(v) {
                        cfg.minimize_effect = s;
                    }
                }
                "show_utilities" => {
                    if let Some(b) = parse_bool(v) {
                        cfg.show_utilities = b;
                    }
                }
                "liquid_gpu" => {
                    if let Some(b) = parse_bool(v) {
                        cfg.liquid_gpu = b;
                    }
                }
                "pinned_order" => {
                    if let Some(arr) = parse_string_array(v) {
                        cfg.pinned_order = arr;
                    }
                }
                _ => {}
            }
        }
        cfg.clamp_in_place();
        cfg
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

fn strip_object_braces(s: &str) -> Option<&str> {
    let s = s.strip_prefix('{')?.strip_suffix('}')?;
    Some(s)
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn parse_string(raw: &str) -> Option<String> {
    let s = raw.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn parse_string_array(raw: &str) -> Option<Vec<String>> {
    let body = raw.trim().strip_prefix('[')?.strip_suffix(']')?.trim();
    if body.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    let mut in_str = false;
    let mut esc = false;
    let mut start = 0usize;
    for (i, ch) in body.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
        } else if ch == '"' {
            in_str = true;
        } else if ch == ',' {
            if let Some(s) = parse_string(&body[start..i]) {
                out.push(s);
            }
            start = i + 1;
        }
    }
    if let Some(s) = parse_string(&body[start..]) {
        out.push(s);
    }
    Some(out)
}

fn parse_json_fields(body: &str) -> Vec<(String, &str)> {
    let mut pairs = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0usize;
    let n = bytes.len();
    while i < n {
        while i < n && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        if i >= n || bytes[i] != b'"' {
            break;
        }
        let k_start = i;
        i += 1;
        let mut esc = false;
        while i < n {
            if esc {
                esc = false;
            } else if bytes[i] == b'\\' {
                esc = true;
            } else if bytes[i] == b'"' {
                i += 1;
                break;
            }
            i += 1;
        }
        let key_raw = &body[k_start..i];
        let Some(key) = parse_string(key_raw) else {
            break;
        };
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n || bytes[i] != b':' {
            break;
        }
        i += 1;
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let v_start = i;
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc_v = false;
        while i < n {
            let b = bytes[i];
            if in_str {
                if esc_v {
                    esc_v = false;
                } else if b == b'\\' {
                    esc_v = true;
                } else if b == b'"' {
                    in_str = false;
                }
            } else if b == b'"' {
                in_str = true;
            } else if b == b'[' || b == b'{' {
                depth += 1;
            } else if b == b']' || b == b'}' {
                depth -= 1;
            } else if b == b',' && depth == 0 {
                break;
            }
            i += 1;
        }
        pairs.push((key, body[v_start..i].trim()));
    }
    pairs
}

/// `%LOCALAPPDATA%\WinRust\dock.json` (portable, no hardcoded drive letter).
pub fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("WinRust").join("dock.json"))
}

static CONFIG: OnceLock<Mutex<DockConfig>> = OnceLock::new();

fn load_or_create_config() -> DockConfig {
    let Some(path) = config_path() else {
        return DockConfig::default();
    };
    if let Ok(text) = std::fs::read_to_string(&path) {
        let cfg = DockConfig::from_json(&text);
        return cfg;
    }
    let cfg = DockConfig::default();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, cfg.to_json());
    cfg
}

pub fn config() -> DockConfig {
    CONFIG.get_or_init(|| Mutex::new(load_or_create_config())).lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn config_liquid_gpu() -> bool {
    CONFIG.get_or_init(|| Mutex::new(load_or_create_config())).lock().unwrap_or_else(|e| e.into_inner()).liquid_gpu
}

pub fn save_pinned_order(order: Vec<String>) {
    let lock = CONFIG.get_or_init(|| Mutex::new(load_or_create_config()));
    let mut cfg = lock.lock().unwrap_or_else(|e| e.into_inner());
    cfg.pinned_order = order;
    cfg.clamp_in_place();
    let json = cfg.to_json();
    drop(cfg);
    if let Some(path) = config_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, json);
    }
}

pub fn reduced_motion_active(cfg: &DockConfig) -> bool {
    if cfg.reduced_motion {
        return true;
    }
    !winrust_common::motion::enabled()
}

// ---------- Spring physics ----------

/// Damped harmonic oscillator integrated with fixed sub-steps and NaN / huge-dt clamping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

impl Spring {
    pub const fn new(initial: f32, stiffness: f32, damping: f32, mass: f32) -> Self {
        Self { pos: initial, vel: 0.0, target: initial, stiffness, damping, mass }
    }

    /// Critically damped envelope (`stiffness = 360`, `damping = 34`, `mass = 1.0`).
    pub const fn critically_damped(initial: f32) -> Self {
        Self::new(initial, 360.0, 34.0, 1.0)
    }

    /// Gently under-damped micro-bounce (`stiffness = 420`, `damping = 18`, `mass = 1.0`).
    pub const fn micro_bounce(initial: f32) -> Self {
        Self::new(initial, 420.0, 18.0, 1.0)
    }

    pub fn snap(&mut self, value: f32) {
        let v = if value.is_finite() { value } else { 0.0 };
        self.pos = v;
        self.target = v;
        self.vel = 0.0;
    }

    pub fn is_settled(&self) -> bool {
        (self.pos - self.target).abs() <= SETTLE_POS_EPS && self.vel.abs() <= SETTLE_VEL_EPS
    }

    pub fn step(&mut self, dt_raw: f32) {
        if !dt_raw.is_finite() || dt_raw <= 0.0 {
            return;
        }
        if !self.pos.is_finite() || !self.vel.is_finite() || !self.target.is_finite() {
            self.snap(if self.target.is_finite() { self.target } else { 0.0 });
            return;
        }
        if self.is_settled() {
            self.pos = self.target;
            self.vel = 0.0;
            return;
        }
        let mass = self.mass.max(0.05);
        let mut remaining = dt_raw.clamp(0.0, MAX_DT_S);
        while remaining > 0.0 {
            let h = remaining.min(SUBSTEP_S);
            let accel = (-self.stiffness * (self.pos - self.target) - self.damping * self.vel) / mass;
            self.vel += accel * h;
            self.pos += self.vel * h;
            remaining -= h;
        }
        if !self.pos.is_finite() || !self.vel.is_finite() {
            self.snap(self.target);
        } else if self.is_settled() {
            self.pos = self.target;
            self.vel = 0.0;
        }
    }
}

/// High-resolution monotonic clock backed by Win32 `QueryPerformanceCounter`.
pub struct QpcClock {
    freq: i64,
    last: i64,
}

impl QpcClock {
    pub fn new() -> Self {
        use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
        let (mut freq, mut now) = (0i64, 0i64);
        unsafe {
            QueryPerformanceFrequency(&mut freq);
            QueryPerformanceCounter(&mut now);
        }
        Self { freq: freq.max(1), last: now }
    }

    pub fn tick_dt(&mut self) -> f32 {
        use windows_sys::Win32::System::Performance::QueryPerformanceCounter;
        let mut now = 0i64;
        unsafe { QueryPerformanceCounter(&mut now) };
        let dt = (now.saturating_sub(self.last) as f64 / self.freq as f64) as f32;
        self.last = now;
        if dt.is_finite() && dt > 0.0 { dt.clamp(0.0, MAX_DT_S) } else { 0.0 }
    }
}

// ---------- Magnification curve & dynamic sub-pixel layout ----------

/// Cosine bell magnification falloff in `[1.0, HARD_MAX_SCALE]`.
pub fn magnification_scale(
    cursor_x: f32,
    rest_cx: f32,
    base_icon_size: f32,
    max_scale: f32,
    effect_radius: f32,
    hover_strength: f32,
    enabled: bool,
    reduced_motion: bool,
) -> f32 {
    if !enabled || reduced_motion || hover_strength <= 0.001 || base_icon_size <= 0.0 {
        return 1.0;
    }
    let capped_max = max_scale.clamp(1.0, HARD_MAX_SCALE);
    let radius = (effect_radius.max(0.5) * base_icon_size).max(1.0);
    let d = (cursor_x - rest_cx).abs();
    if d >= radius || !d.is_finite() {
        return 1.0;
    }
    let bell = 0.5 * (1.0 + (PI * d / radius).cos());
    let strength = hover_strength.clamp(0.0, 1.0);
    (1.0 + (capped_max - 1.0) * bell * strength).clamp(1.0, HARD_MAX_SCALE)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl RectF {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconGeom {
    pub cx: f32,
    pub size: f32,
    pub scale: f32,
    pub lift_y: f32,
    pub rect: RectF,
    pub dot_alpha: f32,
    pub dot_width: f32,
    pub dim: f32,
    pub lifted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DockLayout {
    pub pill: RectF,
    pub divider_x: Option<f32>,
    pub icons: Vec<IconGeom>,
    pub tooltip: Option<RectF>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockHit {
    Icon(usize),
    Pill,
    Tooltip,
    Outside,
}

/// Pure click-through hit test. Every pixel outside the pill, magnified icons, and active
/// tooltip returns `DockHit::Outside`, which maps directly to `HTTRANSPARENT`.
pub fn hit_test(x: f32, y: f32, layout: &DockLayout) -> DockHit {
    if let Some(tip) = layout.tooltip
        && tip.contains(x, y)
    {
        return DockHit::Tooltip;
    }
    for (i, ic) in layout.icons.iter().enumerate() {
        if ic.rect.contains(x, y) {
            return DockHit::Icon(i);
        }
    }
    if layout.pill.contains(x, y) {
        return DockHit::Pill;
    }
    DockHit::Outside
}

// ---------- Per-icon micro-interactions & drag reorder ----------

#[derive(Clone, Debug)]
pub struct IconAnim {
    pub key: isize,
    pub running: bool,
    pub focused: bool,
    pub dot_alpha: Spring,
    pub dot_width: Spring,
    pub click_squash: Spring,
    pub offset_x: Spring,
    pub dim: Spring,
    pub launch_elapsed: Option<f32>,
    pub attention_elapsed: Option<f32>,
    pub attention_glow: bool,
}

impl IconAnim {
    pub fn new(key: isize) -> Self {
        Self {
            key,
            running: false,
            focused: false,
            dot_alpha: Spring::critically_damped(0.0),
            dot_width: Spring::critically_damped(4.0),
            click_squash: Spring::micro_bounce(1.0),
            offset_x: Spring::critically_damped(0.0),
            dim: Spring::critically_damped(0.0),
            launch_elapsed: None,
            attention_elapsed: None,
            attention_glow: false,
        }
    }

    pub fn bounce_offset(&self, max_lift_px: f32, reduced_motion: bool) -> f32 {
        if reduced_motion {
            return 0.0;
        }
        let mut lift = 0.0f32;
        if let Some(t) = self.launch_elapsed {
            let phase = (t / LAUNCH_BOUNCE_PERIOD_S) * PI;
            let hop_idx = (t / LAUNCH_BOUNCE_PERIOD_S).floor();
            let decay = 0.72f32.powf(hop_idx);
            lift = lift.max(phase.sin().abs() * max_lift_px * decay);
        }
        if let Some(t) = self.attention_elapsed {
            let phase = (t / ATTENTION_BOUNCE_PERIOD_S) * PI;
            let hop_idx = (t / ATTENTION_BOUNCE_PERIOD_S).floor();
            let decay = 0.65f32.powf(hop_idx);
            lift = lift.max(phase.sin().abs() * (max_lift_px * 0.62) * decay);
        }
        lift
    }

    pub fn is_settled(&self) -> bool {
        self.dot_alpha.is_settled()
            && self.dot_width.is_settled()
            && self.click_squash.is_settled()
            && self.offset_x.is_settled()
            && self.dim.is_settled()
            && self.launch_elapsed.is_none()
            && self.attention_elapsed.is_none()
    }

    pub fn step(&mut self, dt: f32, reduced_motion: bool) {
        if reduced_motion {
            self.dot_alpha.snap(self.dot_alpha.target);
            self.dot_width.snap(self.dot_width.target);
            self.click_squash.snap(1.0);
            self.offset_x.snap(self.offset_x.target);
            self.dim.snap(self.dim.target);
            self.launch_elapsed = None;
            self.attention_elapsed = None;
            return;
        }
        self.dot_alpha.step(dt);
        self.dot_width.step(dt);
        self.click_squash.step(dt);
        self.offset_x.step(dt);
        self.dim.step(dt);

        if let Some(t) = self.launch_elapsed.as_mut() {
            *t += dt;
            if *t >= LAUNCH_BOUNCE_MAX_S || (self.running && *t >= LAUNCH_BOUNCE_PERIOD_S) {
                self.launch_elapsed = None;
            }
        }
        if let Some(t) = self.attention_elapsed.as_mut() {
            *t += dt;
            if *t >= ATTENTION_BOUNCE_PERIOD_S * 2.0 {
                self.attention_elapsed = None;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DragState {
    pub index: usize,
    pub start_x: f32,
    pub cur_x: f32,
    pub active: bool,
}

impl DragState {
    pub fn begin(index: usize, start_x: f32) -> Self {
        Self { index, start_x, cur_x: start_x, active: false }
    }

    /// Updates drag position; activates only after moving at least `DRAG_THRESHOLD_PX` (`5px`).
    pub fn update(&mut self, x: f32) -> bool {
        self.cur_x = x;
        if !self.active && (x - self.start_x).abs() >= DRAG_THRESHOLD_PX {
            self.active = true;
        }
        self.active
    }
}

/// Tooltip fade + upward slide tracker (`180ms` initial delay, instant switch across siblings).
#[derive(Clone, Debug)]
pub struct TooltipState {
    pub active_idx: Option<usize>,
    pub visible: bool,
    pub hover_ms: u64,
    pub last_idx: Option<usize>,
    pub opacity: Spring,
    pub lift: Spring,
    pub anchor_x: Spring,
}

impl Default for TooltipState {
    fn default() -> Self {
        Self {
            active_idx: None,
            visible: false,
            hover_ms: 0,
            last_idx: None,
            opacity: Spring::new(0.0, 520.0, 44.0, 1.0),
            lift: Spring::new(5.0, 520.0, 44.0, 1.0),
            anchor_x: Spring::critically_damped(0.0),
        }
    }
}

impl TooltipState {
    pub fn set_hover(&mut self, idx: Option<usize>, anchor_x: f32, dt_ms: u64) {
        if idx.is_none() {
            self.active_idx = None;
            self.visible = false;
            self.hover_ms = 0;
            self.opacity.target = 0.0;
            self.lift.target = 5.0;
            return;
        }
        let target_idx = idx;
        if self.visible && self.last_idx != target_idx {
            // Instant swap when sliding between adjacent dock icons.
            self.active_idx = target_idx;
            self.last_idx = target_idx;
            self.anchor_x.snap(anchor_x);
            self.opacity.target = 1.0;
            self.lift.target = 0.0;
            return;
        }
        if self.last_idx != target_idx {
            self.last_idx = target_idx;
            self.hover_ms = 0;
            self.anchor_x.snap(anchor_x);
        } else {
            self.anchor_x.target = anchor_x;
        }
        self.hover_ms = self.hover_ms.saturating_add(dt_ms);
        if self.hover_ms >= TOOLTIP_DELAY_MS {
            self.visible = true;
            self.active_idx = target_idx;
            self.opacity.target = 1.0;
            self.lift.target = 0.0;
        }
    }

    pub fn step(&mut self, dt: f32, reduced_motion: bool) {
        if reduced_motion {
            self.opacity.snap(self.opacity.target);
            self.lift.snap(self.lift.target);
            self.anchor_x.snap(self.anchor_x.target);
            return;
        }
        self.opacity.step(dt);
        self.lift.step(dt);
        self.anchor_x.step(dt);
    }

    pub fn is_settled(&self) -> bool {
        self.opacity.is_settled() && self.lift.is_settled() && self.anchor_x.is_settled()
    }
}

/// Right-click context menu fade + scale (`0.96 -> 1.0` over `130ms`).
pub fn menu_anim_curve(elapsed_ms: f32, reduced_motion: bool) -> (f32, f32) {
    if reduced_motion || elapsed_ms >= MENU_ANIM_MS {
        return (1.0, 1.0);
    }
    let t = (elapsed_ms / MENU_ANIM_MS).clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
    (e, 0.96 + 0.04 * e)
}

/// Genie-lite minimize/restore interpolation (`180ms` ease-out).
pub fn genie_lite_rect(from: RectF, to: RectF, elapsed_ms: f32, enabled: bool, reduced_motion: bool) -> Option<RectF> {
    if !enabled || reduced_motion || elapsed_ms >= GENIE_LITE_MS {
        return None;
    }
    let t = (elapsed_ms / GENIE_LITE_MS).clamp(0.0, 1.0);
    let e = 1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t);
    let lerp = |a: f32, b: f32| a + (b - a) * e;
    Some(RectF {
        left: lerp(from.left, to.left),
        top: lerp(from.top, to.top),
        right: lerp(from.right, to.right),
        bottom: lerp(from.bottom, to.bottom),
    })
}

/// Reorders `order` cleanly when dragging item `from` onto slot `to`.
pub fn apply_reorder<T>(order: &mut [T], from: usize, to: usize) -> bool {
    if from >= order.len() || to >= order.len() || from == to {
        return false;
    }
    if from < to {
        order[from..=to].rotate_left(1);
    } else {
        order[to..=from].rotate_right(1);
    }
    true
}

/// Full Dock motion state. Kept per-thread on the UI thread; zero allocations during settled idle.
pub struct DockAnimState {
    pub hover_strength: Spring,
    pub pill_width: Spring,
    pub auto_hide_y: Spring,
    pub cursor_x: Option<f32>,
    pub cursor_y: Option<f32>,
    pub icons: Vec<IconAnim>,
    pub drag: Option<DragState>,
    pub tooltip: TooltipState,
    pub last_layout: Option<DockLayout>,
    clock: QpcClock,
}

impl Default for DockAnimState {
    fn default() -> Self {
        Self {
            hover_strength: Spring::critically_damped(0.0),
            pill_width: Spring::critically_damped(0.0),
            auto_hide_y: Spring::new(0.0, 340.0, 32.0, 1.0),
            cursor_x: None,
            cursor_y: None,
            icons: Vec::new(),
            drag: None,
            tooltip: TooltipState::default(),
            last_layout: None,
            clock: QpcClock::new(),
        }
    }
}

impl DockAnimState {
    pub fn sync_icon(&mut self, idx: usize, key: isize, running: bool, focused: bool, attention: bool) {
        if self.icons.len() <= idx {
            self.icons.resize_with(idx + 1, || IconAnim::new(0));
        }
        let ic = &mut self.icons[idx];
        ic.key = key;
        let was_running = ic.running;
        ic.running = running;
        ic.focused = focused;
        if running && !was_running {
            // Stop launch bounce once the app window appears.
            if ic.launch_elapsed.is_some() {
                ic.launch_elapsed = None;
            }
        }
        ic.dot_alpha.target = if running { if focused { 0.92 } else { 0.50 } } else { 0.0 };
        ic.dot_width.target = if focused { 12.0 } else { 4.0 };
        if attention && !focused && !ic.attention_glow {
            ic.attention_elapsed = Some(0.0);
            ic.attention_glow = true;
        } else if focused || !attention {
            ic.attention_glow = false;
        }
    }

    pub fn trigger_launch_bounce(&mut self, idx: usize) {
        if let Some(ic) = self.icons.get_mut(idx) {
            ic.launch_elapsed = Some(0.0);
        }
    }

    pub fn press_down(&mut self, idx: usize, start_x: f32) {
        if let Some(ic) = self.icons.get_mut(idx) {
            ic.click_squash.target = 0.91;
            ic.dim.target = 0.18;
        }
        self.drag = Some(DragState::begin(idx, start_x));
    }

    pub fn release_press(&mut self) -> Option<DragState> {
        for ic in &mut self.icons {
            ic.click_squash.target = 1.0;
            ic.dim.target = 0.0;
            ic.offset_x.target = 0.0;
        }
        self.drag.take()
    }

    pub fn cancel_drag(&mut self) {
        let _ = self.release_press();
    }

    pub fn on_cursor_move(&mut self, x: f32, y: f32) {
        self.cursor_x = Some(x);
        self.cursor_y = Some(y);
        self.hover_strength.target = 1.0;
        if let Some(drag) = self.drag.as_mut() {
            drag.update(x);
        }
    }

    pub fn on_cursor_leave(&mut self) {
        self.cursor_x = None;
        self.cursor_y = None;
        self.hover_strength.target = 0.0;
        self.tooltip.set_hover(None, 0.0, 0);
    }

    pub fn step_with_dt(&mut self, dt: f32, cfg: &DockConfig) {
        let reduced = reduced_motion_active(cfg);
        if reduced {
            self.hover_strength.snap(0.0);
            self.pill_width.snap(self.pill_width.target);
            self.auto_hide_y.snap(self.auto_hide_y.target);
        } else {
            self.hover_strength.step(dt);
            self.pill_width.step(dt);
            self.auto_hide_y.step(dt);
        }
        for ic in &mut self.icons {
            ic.step(dt, reduced);
        }
        self.tooltip.step(dt, reduced);
    }

    pub fn step(&mut self) {
        let dt = self.clock.tick_dt();
        let cfg = config();
        self.step_with_dt(dt, &cfg);
    }

    pub fn is_settled(&self) -> bool {
        self.hover_strength.is_settled()
            && self.pill_width.is_settled()
            && self.auto_hide_y.is_settled()
            && self.tooltip.is_settled()
            && self.drag.as_ref().is_none_or(|d| !d.active)
            && self.icons.iter().all(IconAnim::is_settled)
    }

    /// Computes bottom-anchored sub-pixel layout for `count` dock icons plus optional utility band.
    pub fn compute_layout(
        &mut self,
        win_w: f32,
        win_h: f32,
        scale_dpi: f32,
        rest_icon_px: f32,
        spacing_px: f32,
        utility_w_px: f32,
        icon_count: usize,
        cfg: &DockConfig,
    ) -> DockLayout {
        let reduced = reduced_motion_active(cfg);
        let pad_x = PILL_PAD_X * scale_dpi;
        let bottom_gap = FLOATING_BOTTOM_GAP * scale_dpi;
        let pill_h = (rest_icon_px + 14.0 * scale_dpi).min(win_h - bottom_gap).max(rest_icon_px);
        let pill_bot = win_h - bottom_gap + self.auto_hide_y.pos;
        let pill_top = pill_bot - pill_h;
        let baseline_y = pill_bot - 7.0 * scale_dpi;

        let n = icon_count;
        let rest_group_w = if n > 0 {
            n as f32 * rest_icon_px + (n.saturating_sub(1)) as f32 * spacing_px
        } else {
            0.0
        };
        let div_gap = if cfg.show_utilities && utility_w_px > 0.0 && n > 0 { 17.0 * scale_dpi } else { 0.0 };
        let util_w = if cfg.show_utilities { utility_w_px.max(0.0) } else { 0.0 };
        let total_rest_w = pad_x * 2.0 + rest_group_w + div_gap + util_w;
        let left_rest = ((win_w - total_rest_w) * 0.5).max(0.0) + pad_x;

        let cursor_x = self.cursor_x.unwrap_or(-10_000.0);
        let mut scales = Vec::with_capacity(n);
        let mut dyn_group_w = 0.0f32;
        for i in 0..n {
            let rest_cx = left_rest + i as f32 * (rest_icon_px + spacing_px) + rest_icon_px * 0.5;
            let mag = magnification_scale(
                cursor_x,
                rest_cx,
                rest_icon_px,
                cfg.max_scale,
                cfg.effect_radius,
                self.hover_strength.pos,
                cfg.magnification_enabled,
                reduced,
            );
            let squash = self.icons.get(i).map_or(1.0, |ic| ic.click_squash.pos);
            let lift_drag = self.drag.as_ref().is_some_and(|d| d.active && d.index == i);
            let s = (mag * squash * if lift_drag { 1.06 } else { 1.0 }).clamp(0.75, HARD_MAX_SCALE * 1.08);
            scales.push((s, mag, lift_drag));
            dyn_group_w += rest_icon_px * s;
            if i + 1 < n {
                dyn_group_w += spacing_px;
            }
        }

        let target_pill_w = (pad_x * 2.0 + dyn_group_w + div_gap + util_w).min(win_w);
        if self.pill_width.pos <= 0.0 || reduced {
            self.pill_width.snap(target_pill_w);
        } else {
            self.pill_width.target = target_pill_w;
        }
        let pw = self.pill_width.pos.clamp(0.0, win_w);
        let pill_left = ((win_w - pw) * 0.5).max(0.0);
        let pill_right = (pill_left + pw).min(win_w);
        let pill = RectF { left: pill_left, top: pill_top, right: pill_right, bottom: pill_bot };

        let mut x = pill_left + pad_x;
        let max_lift = 10.0 * scale_dpi;
        let mut icons = Vec::with_capacity(n);
        for (i, &(s, mag, lifted)) in scales.iter().enumerate() {
            let size = rest_icon_px * s;
            let anim = self.icons.get(i);
            let off_x = anim.map_or(0.0, |a| a.offset_x.pos);
            let bounce_y = anim.map_or(0.0, |a| a.bounce_offset(max_lift, reduced));
            let cx = if lifted {
                self.drag.as_ref().map_or(x + size * 0.5, |d| d.cur_x.clamp(pill_left + size * 0.5, pill_right - size * 0.5))
            } else {
                x + size * 0.5 + off_x
            };
            let top = baseline_y - size - bounce_y - if lifted { 4.0 * scale_dpi } else { 0.0 };
            let rect = RectF { left: cx - size * 0.5, top, right: cx + size * 0.5, bottom: top + size };
            icons.push(IconGeom {
                cx,
                size,
                scale: mag,
                lift_y: bounce_y,
                rect,
                dot_alpha: anim.map_or(0.0, |a| a.dot_alpha.pos),
                dot_width: anim.map_or(4.0, |a| a.dot_width.pos),
                dim: anim.map_or(0.0, |a| a.dim.pos),
                lifted,
            });
            x += size + spacing_px;
        }
        let divider_x = (div_gap > 0.0).then(|| (x - spacing_px + div_gap * 0.5).round());
        let tooltip = self.tooltip.active_idx.filter(|_| self.tooltip.opacity.pos > 0.05).and_then(|idx| {
            let ic = icons.get(idx)?;
            let tw = 84.0 * scale_dpi;
            let th = 26.0 * scale_dpi;
            let tx = ic.cx;
            let bottom = ic.rect.top - 6.0 * scale_dpi + self.tooltip.lift.pos * scale_dpi;
            Some(RectF { left: tx - tw * 0.5, top: bottom - th, right: tx + tw * 0.5, bottom })
        });
        let layout = DockLayout { pill, divider_x, icons, tooltip };
        self.last_layout = Some(layout.clone());
        layout
    }
}

thread_local! {
    static STATE: RefCell<DockAnimState> = RefCell::new(DockAnimState::default());
}

pub fn with_state<R>(f: impl FnOnce(&mut DockAnimState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

pub fn is_settled() -> bool {
    STATE.with(|s| s.borrow().is_settled())
}

pub fn cancel_drag() {
    STATE.with(|s| s.borrow_mut().cancel_drag());
}

pub fn on_cursor_move(x: f32, y: f32) {
    STATE.with(|s| s.borrow_mut().on_cursor_move(x, y));
}

pub fn on_cursor_leave() {
    STATE.with(|s| s.borrow_mut().on_cursor_leave());
}

pub fn step() {
    STATE.with(|s| s.borrow_mut().step());
}

pub fn inside_rounded_rect(x: f32, y: f32, rect: RectF, radius: f32) -> bool {
    if !rect.contains(x, y) {
        return false;
    }
    let r = radius.clamp(0.0, (rect.right - rect.left).min(rect.bottom - rect.top) * 0.5);
    if r <= 0.5 {
        return true;
    }
    let cx = if x < rect.left + r {
        rect.left + r
    } else if x > rect.right - r {
        rect.right - r
    } else {
        return true;
    };
    let cy = if y < rect.top + r {
        rect.top + r
    } else if y > rect.bottom - r {
        rect.bottom - r
    } else {
        return true;
    };
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= r * r
}

pub fn last_hit_test(x: f32, y: f32) -> Option<DockHit> {
    STATE.with(|s| s.borrow().last_layout.as_ref().map(|l| hit_test(x, y, l)))
}

pub fn last_pill_hit_rounded(x: f32, y: f32, radius: f32) -> Option<bool> {
    STATE.with(|s| s.borrow().last_layout.as_ref().map(|l| inside_rounded_rect(x, y, l.pill, radius)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_and_settles() {
        let mut s = Spring::critically_damped(0.0);
        s.target = 1.0;
        for _ in 0..90 {
            s.step(1.0 / 60.0);
        }
        assert!(s.is_settled(), "critically damped spring did not settle: {s:?}");
        assert!((s.pos - 1.0).abs() < 0.002);

        let mut b = Spring::micro_bounce(0.91);
        b.target = 1.0;
        let mut peaked = false;
        for _ in 0..120 {
            b.step(1.0 / 60.0);
            if b.pos > 1.005 {
                peaked = true;
            }
        }
        assert!(peaked, "micro-bounce should overshoot slightly");
        assert!(b.is_settled(), "micro-bounce did not settle: {b:?}");
    }

    #[test]
    fn spring_clamps_huge_dt_and_guards_nan() {
        let mut s = Spring::critically_damped(0.0);
        s.target = 10.0;
        s.step(10.0);
        assert!(s.pos.is_finite() && s.vel.is_finite());
        assert!(s.pos > 0.0 && s.pos < 10.5, "huge dt must clamp to MAX_DT_S: {s:?}");

        s.step(-0.5);
        assert!(s.pos.is_finite());
        s.step(f32::NAN);
        assert!(s.pos.is_finite());
        s.pos = f32::NAN;
        s.step(0.016);
        assert_eq!(s.pos, 10.0);
        assert_eq!(s.vel, 0.0);
    }

    #[test]
    fn magnification_is_symmetric_and_clamped() {
        let peak = magnification_scale(100.0, 100.0, 42.0, 1.45, 2.3, 1.0, true, false);
        let left = magnification_scale(70.0, 100.0, 42.0, 1.45, 2.3, 1.0, true, false);
        let right = magnification_scale(130.0, 100.0, 42.0, 1.45, 2.3, 1.0, true, false);
        let far = magnification_scale(300.0, 100.0, 42.0, 1.45, 2.3, 1.0, true, false);
        let capped = magnification_scale(100.0, 100.0, 42.0, 3.0, 2.3, 1.0, true, false);
        let reduced = magnification_scale(100.0, 100.0, 42.0, 1.45, 2.3, 1.0, true, true);
        assert!((peak - 1.45).abs() < 1e-4);
        assert!((left - right).abs() < 1e-4);
        assert!(left > 1.0 && left < peak);
        assert_eq!(far, 1.0);
        assert!((capped - HARD_MAX_SCALE).abs() < 1e-4);
        assert_eq!(reduced, 1.0);
    }

    #[test]
    fn drag_reorder_threshold_and_swap() {
        let mut d = DragState::begin(1, 100.0);
        assert!(!d.update(104.0));
        assert!(d.update(106.0));
        let mut order = vec!["a", "b", "c", "d"];
        assert!(apply_reorder(&mut order, 1, 3));
        assert_eq!(order, vec!["a", "c", "d", "b"]);
        assert!(apply_reorder(&mut order, 3, 0));
        assert_eq!(order, vec!["b", "a", "c", "d"]);
        assert!(!apply_reorder(&mut order, 2, 2));
        assert!(!apply_reorder(&mut order, 0, 9));

        let mut st = DockAnimState::default();
        st.press_down(0, 50.0);
        st.on_cursor_move(60.0, 10.0);
        assert!(st.drag.as_ref().is_some_and(|x| x.active));
        st.cancel_drag();
        assert!(st.drag.is_none());
    }

    #[test]
    fn hit_test_click_through_outside_pill_and_icons() {
        let mut st = DockAnimState::default();
        let cfg = DockConfig { reduced_motion: false, ..Default::default() };
        st.hover_strength.snap(1.0);
        st.cursor_x = Some(200.0);
        let lay = st.compute_layout(640.0, 110.0, 1.0, 42.0, 8.0, 0.0, 5, &cfg);
        assert_eq!(hit_test(4.0, 4.0, &lay), DockHit::Outside);
        assert_eq!(hit_test(635.0, 108.0, &lay), DockHit::Outside);
        let mid_icon = &lay.icons[2];
        assert_eq!(hit_test(mid_icon.cx, mid_icon.rect.top + 4.0, &lay), DockHit::Icon(2));
        assert_eq!(hit_test(lay.pill.left + 2.0, lay.pill.bottom - 2.0, &lay), DockHit::Pill);
    }

    #[test]
    fn dock_config_roundtrip_and_invalid_json_fallback() {
        let mut cfg = DockConfig {
            magnification_enabled: false,
            base_icon_size: 48.0,
            max_scale: 1.6,
            effect_radius: 2.5,
            spacing: 10.0,
            auto_hide: true,
            reduced_motion: true,
            minimize_effect: "none".to_string(),
            show_utilities: false,
            liquid_gpu: false,
            pinned_order: vec!["explorer.exe".into(), "chrome.exe".into()],
        };
        cfg.clamp_in_place();
        let round = DockConfig::from_json(&cfg.to_json());
        assert_eq!(round, cfg);

        let fallback = DockConfig::from_json("{invalid json");
        assert_eq!(fallback, DockConfig::default());

        let clamped = DockConfig::from_json(r#"{"max_scale": 9.9, "base_icon_size": 999}"#);
        assert_eq!(clamped.max_scale, HARD_MAX_SCALE);
        assert_eq!(clamped.base_icon_size, 64.0);
    }

    #[test]
    fn bench_dock_hover_sweep_1000_frames_and_gdi_handles() {
        if std::env::var_os("WINRUST_DOCK_BENCH_CHILD").is_none() {
            let Ok(me) = std::env::current_exe() else {
                panic!("failed to locate current test binary");
            };
            let out = std::process::Command::new(me)
                .args([
                    "dock_anim::tests::bench_dock_hover_sweep_1000_frames_and_gdi_handles",
                    "--exact",
                    "--nocapture",
                ])
                .env("WINRUST_DOCK_BENCH_CHILD", "1")
                .output();
            let out = match out {
                Ok(o) => o,
                Err(e) => panic!("failed to spawn isolated dock benchmark child: {e}"),
            };
            print!("{}", String::from_utf8_lossy(&out.stdout));
            eprint!("{}", String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success(), "isolated dock benchmark child failed");
            return;
        }

        use std::time::Instant;
        use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetGuiResources(h_process: windows_sys::Win32::Foundation::HANDLE, ui_flags: u32) -> u32;
        }
        const GR_GDIOBJECTS: u32 = 0;
        const GR_USEROBJECTS: u32 = 1;

        let proc = unsafe { GetCurrentProcess() };
        let gdi_before = unsafe { GetGuiResources(proc, GR_GDIOBJECTS) };
        let user_before = unsafe { GetGuiResources(proc, GR_USEROBJECTS) };

        let (w, h) = (720i32, 112i32);
        let screen = unsafe { GetDC(std::ptr::null_mut()) };
        let dc = unsafe { CreateCompatibleDC(screen) };
        let (bmp, bits) = unsafe { crate::mac::dib(screen, w, h) };
        unsafe { ReleaseDC(std::ptr::null_mut(), screen) };
        assert!(!dc.is_null() && !bmp.is_null() && !bits.is_null());
        let old = unsafe { SelectObject(dc, bmp) };

        let mut st = DockAnimState::default();
        let cfg = DockConfig::default();
        for i in 0..10 {
            st.sync_icon(i, i as isize + 1, i < 4, i == 1, false);
        }
        let mut frame_us = Vec::with_capacity(1000);
        st.on_cursor_move(100.0, 75.0);
        for frame in 0..1000 {
            let t0 = Instant::now();
            let sweep = 80.0 + (frame % 560) as f32;
            st.on_cursor_move(sweep, 75.0);
            st.step_with_dt(1.0 / 120.0, &cfg);
            let lay = st.compute_layout(w as f32, h as f32, 1.0, 42.0, 8.0, 120.0, 10, &cfg);
            unsafe {
                let px = std::slice::from_raw_parts_mut(bits, (w * h) as usize);
                px.fill(0);
                let _f = crate::liquid::frame(dc, bits, w, h);
                crate::liquid::fill(
                    dc,
                    lay.pill.left,
                    lay.pill.top,
                    lay.pill.right - lay.pill.left,
                    lay.pill.bottom - lay.pill.top,
                    PILL_CORNER_RADIUS,
                    0x001E_1C1C,
                    0.78,
                );
                for ic in &lay.icons {
                    crate::liquid::fill(dc, ic.rect.left, ic.rect.top, ic.size, ic.size, 8.0, 0x0052_5256, 0.85);
                    if ic.dot_alpha > 0.02 {
                        crate::liquid::fill(
                            dc,
                            ic.cx - ic.dot_width * 0.5,
                            lay.pill.bottom - 5.0,
                            ic.dot_width,
                            3.0,
                            1.5,
                            0x00ED_ECEC,
                            ic.dot_alpha,
                        );
                    }
                }
            }
            frame_us.push(t0.elapsed().as_secs_f64() * 1000.0);
        }

        // Verify animation settles cleanly (< 1s) after cursor leaves (zero idle CPU).
        st.on_cursor_leave();
        for _ in 0..120 {
            st.step_with_dt(1.0 / 120.0, &cfg);
        }
        assert!(st.is_settled(), "dock animation should settle within 1s after cursor leaves");

        unsafe {
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
        }

        let gdi_after = unsafe { GetGuiResources(proc, GR_GDIOBJECTS) };
        let user_after = unsafe { GetGuiResources(proc, GR_USEROBJECTS) };

        frame_us.sort_by(|a, b| a.total_cmp(b));
        let p50 = frame_us[frame_us.len() * 50 / 100];
        let p95 = frame_us[frame_us.len() * 95 / 100];
        let p99 = frame_us[frame_us.len() * 99 / 100];
        println!("DOCK_BENCH frames=1000 p50={p50:.3}ms p95={p95:.3}ms p99={p99:.3}ms gdi={gdi_before}->{gdi_after} user={user_before}->{user_after}");
        assert!(gdi_after <= gdi_before + 2, "GDI handle leak detected: {gdi_before} -> {gdi_after}");
        assert!(user_after <= user_before + 2, "USER handle leak detected: {user_before} -> {user_after}");
        if !cfg!(debug_assertions) {
            assert!(p95 <= 8.0, "release dock p95 frame time exceeded 8 ms: {p95:.3} ms");
        }
    }
}
