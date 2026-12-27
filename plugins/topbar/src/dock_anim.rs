//! Lean macOS Dock spring engine for WinOS Rust (`%LOCALAPPDATA%\WinOSRust\dock.json`).
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;

pub const DEFAULT_BASE_ICON_SIZE: f32 = 42.0;
pub const DEFAULT_MAX_SCALE: f32 = 1.45;
pub const DEFAULT_EFFECT_RADIUS: f32 = 2.3;
pub const DEFAULT_SPACING: f32 = 8.0;
pub const MAX_DT_S: f32 = 0.05;

#[derive(Clone, Debug, PartialEq)]
pub struct DockConfig {
    pub magnification_enabled: bool,
    pub base_icon_size: f32,
    pub max_scale: f32,
    pub effect_radius: f32,
    pub spacing: f32,
    pub reduced_motion: bool,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            magnification_enabled: true,
            base_icon_size: DEFAULT_BASE_ICON_SIZE,
            max_scale: DEFAULT_MAX_SCALE,
            effect_radius: DEFAULT_EFFECT_RADIUS,
            spacing: DEFAULT_SPACING,
            reduced_motion: false,
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("WinOSRust").join("dock.json"))
}

pub fn config() -> DockConfig {
    let mut cfg = DockConfig::default();
    let Some(path) = config_path() else { return cfg };
    let Ok(text) = std::fs::read_to_string(path) else { return cfg };
    for line in text.lines() {
        let l = line.trim().trim_end_matches(',');
        let Some((k, v)) = l.split_once(':') else { continue };
        let key = k.trim().trim_matches('"');
        let val = v.trim();
        match key {
            "magnification_enabled" => cfg.magnification_enabled = val == "true",
            "reduced_motion" => cfg.reduced_motion = val == "true",
            "base_icon_size" => if let Ok(n) = val.parse::<f32>() { cfg.base_icon_size = n.clamp(24.0, 72.0); },
            "max_scale" => if let Ok(n) = val.parse::<f32>() { cfg.max_scale = n.clamp(1.0, 1.75); },
            "effect_radius" => if let Ok(n) = val.parse::<f32>() { cfg.effect_radius = n.clamp(0.5, 5.0); },
            "spacing" => if let Ok(n) = val.parse::<f32>() { cfg.spacing = n.clamp(2.0, 20.0); },
            _ => {}
        }
    }
    cfg
}

pub fn config_liquid_gpu() -> bool { false }

pub fn reduced_motion_active(cfg: &DockConfig) -> bool {
    cfg.reduced_motion || !winrust_common::motion::enabled()
}

pub fn magnification_active() -> bool {
    let cfg = config();
    cfg.magnification_enabled && !reduced_motion_active(&cfg)
}

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub pos: f32,
    pub velocity: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl Spring {
    pub const fn new(initial: f32, stiffness: f32, damping: f32, _mass: f32) -> Self {
        Self { pos: initial, velocity: 0.0, target: initial, stiffness, damping }
    }

    pub fn snap(&mut self, v: f32) {
        self.pos = v;
        self.target = v;
        self.velocity = 0.0;
    }

    pub fn is_settled(&self) -> bool {
        (self.pos - self.target).abs() <= 0.002 && self.velocity.abs() <= 0.002
    }

    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, MAX_DT_S);
        let force = (self.target - self.pos) * self.stiffness - self.velocity * self.damping;
        self.velocity += force * dt;
        self.pos += self.velocity * dt;
        if self.is_settled() {
            self.pos = self.target;
            self.velocity = 0.0;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Clone, Debug, Default)]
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

#[derive(Clone, Debug, Default)]
pub struct DockLayout {
    pub pill: RectF,
    pub divider_x: Option<f32>,
    pub icons: Vec<IconGeom>,
    pub tooltip: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockHit {
    Outside,
    Pill,
    Icon(usize),
}

pub fn inside_rounded_rect(x: f32, y: f32, rect: RectF, radius: f32) -> bool {
    if x < rect.left || x > rect.right || y < rect.top || y > rect.bottom {
        return false;
    }
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let r = radius.clamp(0.0, (w.min(h) * 0.5).max(0.0));
    if r <= 0.0 {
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
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= r * r
}

pub fn hit_test(x: f32, y: f32, layout: &DockLayout) -> DockHit {
    for (idx, ic) in layout.icons.iter().enumerate() {
        if x >= ic.rect.left && x <= ic.rect.right && y >= ic.rect.top && y <= ic.rect.bottom {
            return DockHit::Icon(idx);
        }
    }
    let p = layout.pill;
    if x >= p.left && x <= p.right && y >= p.top && y <= p.bottom {
        DockHit::Pill
    } else {
        DockHit::Outside
    }
}

pub fn magnification_scale(
    cursor_x: f32,
    icon_cx: f32,
    rest_size: f32,
    max_scale: f32,
    effect_radius: f32,
    hover_strength: f32,
    enabled: bool,
    reduced_motion: bool,
) -> f32 {
    if !enabled || reduced_motion || hover_strength <= 0.001 || rest_size <= 1.0 {
        return 1.0;
    }
    let dist_icons = (cursor_x - icon_cx).abs() / rest_size.max(1.0);
    let sigma = (effect_radius * 0.52).max(0.45);
    let bell = (-0.5 * (dist_icons / sigma).powi(2)).exp();
    1.0 + (max_scale - 1.0).max(0.0) * bell * hover_strength.clamp(0.0, 1.0)
}

#[derive(Clone, Debug)]
pub struct IconAnim {
    pub key: isize,
    pub click_squash: Spring,
    pub dot_width: Spring,
    pub dot_alpha: Spring,
    bounce_timer: Option<f32>,
    bounce_unit: f32,
}

impl Default for IconAnim {
    fn default() -> Self {
        Self {
            key: 0,
            click_squash: Spring::new(1.0, 420.0, 28.0, 1.0),
            dot_width: Spring::new(0.0, 320.0, 26.0, 1.0),
            dot_alpha: Spring::new(0.0, 300.0, 28.0, 1.0),
            bounce_timer: None,
            bounce_unit: 0.0,
        }
    }
}

impl IconAnim {
    pub fn bounce_offset(&self, amp: f32, reduced: bool) -> f32 {
        if reduced { 0.0 } else { self.bounce_unit * amp }
    }
}

pub struct DockAnimState {
    pub cursor_x: Option<f32>,
    pub cursor_x_spring: Spring,
    pub cursor_tracking: bool,
    pub hover_strength: Spring,
    pub icons: Vec<IconAnim>,
    pub last_layout: Option<DockLayout>,
    last_tick: Instant,
}

impl Default for DockAnimState {
    fn default() -> Self {
        Self {
            cursor_x: None,
            cursor_x_spring: Spring::new(0.0, 520.0, 46.0, 1.0),
            cursor_tracking: false,
            hover_strength: Spring::new(0.0, 300.0, 28.0, 1.0),
            icons: Vec::new(),
            last_layout: None,
            last_tick: Instant::now(),
        }
    }
}

impl DockAnimState {
    pub fn ensure_icon(&mut self, idx: usize) -> &mut IconAnim {
        if self.icons.len() <= idx {
            self.icons.resize_with(idx + 1, IconAnim::default);
        }
        &mut self.icons[idx]
    }

    pub fn sync_icon(&mut self, idx: usize, key: isize, running: bool, active: bool, attention: bool) {
        let ic = self.ensure_icon(idx);
        if ic.key != key {
            ic.key = key;
            ic.bounce_timer = None;
            ic.bounce_unit = 0.0;
        }
        ic.dot_width.target = if !running { 0.0 } else if active { 14.0 } else { 5.0 };
        ic.dot_alpha.target = if attention { 1.0 } else if active { 0.80 } else if running { 0.45 } else { 0.0 };
    }

    pub fn press_down(&mut self, idx: usize, _x: f32) {
        let ic = self.ensure_icon(idx);
        ic.click_squash.target = 0.88;
        ic.click_squash.pos = 0.90;
    }

    pub fn trigger_launch_bounce(&mut self, idx: usize) {
        let ic = self.ensure_icon(idx);
        ic.click_squash.target = 1.0;
        ic.bounce_timer = Some(0.0);
    }

    pub fn on_cursor_move(&mut self, x: f32, _y: f32) {
        self.cursor_x = Some(x);
        if !self.cursor_tracking {
            self.cursor_x_spring.snap(x);
            self.cursor_tracking = true;
        } else {
            self.cursor_x_spring.target = x;
        }
        self.hover_strength.target = 1.0;
    }

    pub fn on_cursor_leave(&mut self) {
        self.hover_strength.target = 0.0;
        self.cursor_tracking = false;
    }

    pub fn step_with_dt(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, MAX_DT_S);
        self.hover_strength.step(dt);
        if self.cursor_tracking || self.hover_strength.pos > 0.002 {
            self.cursor_x_spring.step(dt);
        } else {
            self.cursor_x = None;
        }
        for ic in &mut self.icons {
            if !ic.click_squash.is_settled() {
                ic.click_squash.step(dt);
                if ic.click_squash.target < 1.0 && (ic.click_squash.pos - ic.click_squash.target).abs() < 0.02 {
                    ic.click_squash.target = 1.0;
                }
            }
            if let Some(t) = ic.bounce_timer.as_mut() {
                *t += dt;
                if *t >= 0.9 {
                    ic.bounce_timer = None;
                    ic.bounce_unit = 0.0;
                } else {
                    ic.bounce_unit = (std::f32::consts::PI * (*t / 0.45)).sin().abs() * (1.0 - *t / 0.95);
                }
            } else {
                ic.bounce_unit = 0.0;
            }
            ic.dot_width.step(dt);
            ic.dot_alpha.step(dt);
        }
    }

    pub fn is_settled(&self) -> bool {
        self.hover_strength.is_settled()
            && (!self.cursor_tracking || self.cursor_x_spring.is_settled())
            && self.icons.iter().all(|ic| {
                ic.bounce_timer.is_none()
                    && ic.click_squash.is_settled()
                    && ic.dot_width.is_settled()
                    && ic.dot_alpha.is_settled()
            })
    }
}

thread_local! {
    static STATE: RefCell<DockAnimState> = RefCell::new(DockAnimState::default());
}

pub fn with_state<R>(f: impl FnOnce(&mut DockAnimState) -> R) -> R {
    STATE.with_borrow_mut(f)
}

pub fn is_settled() -> bool {
    STATE.with_borrow(|s| s.is_settled())
}

pub fn cancel_drag() {}

pub fn on_cursor_move(x: f32, y: f32) {
    STATE.with_borrow_mut(|s| {
        if !s.cursor_tracking {
            s.last_tick = Instant::now();
        }
        s.on_cursor_move(x, y);
    });
}

pub fn on_cursor_leave() {
    STATE.with_borrow_mut(|s| s.on_cursor_leave());
}

pub fn step() {
    STATE.with_borrow_mut(|s| {
        let now = Instant::now();
        let dt = now.duration_since(s.last_tick).as_secs_f32().clamp(0.001, MAX_DT_S);
        s.last_tick = now;
        s.step_with_dt(dt);
    });
}

pub fn last_hit_test(x: f32, y: f32) -> Option<DockHit> {
    STATE.with_borrow(|s| s.last_layout.as_ref().map(|l| hit_test(x, y, l)))
}

pub fn last_pill_hit_rounded(x: f32, y: f32, radius: f32) -> Option<bool> {
    STATE.with_borrow(|s| {
        s.last_layout
            .as_ref()
            .map(|l| inside_rounded_rect(x, y, l.pill, radius))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_chase_smooths_and_leave_decays_to_settled() {
        let mut s = DockAnimState::default();
        assert!(s.is_settled());
        s.on_cursor_move(100.0, 20.0);
        assert_eq!(s.cursor_x_spring.pos, 100.0);
        s.on_cursor_move(220.0, 20.0);
        s.step_with_dt(0.016);
        assert!(s.cursor_x_spring.pos > 100.0 && s.cursor_x_spring.pos < 220.0);
        assert!(!s.is_settled());
        s.on_cursor_leave();
        for _ in 0..80 {
            s.step_with_dt(0.016);
        }
        assert!(s.is_settled());
        assert!(s.hover_strength.pos <= 0.002);
    }
}
