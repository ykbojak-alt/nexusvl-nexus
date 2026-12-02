//! Degrade ladder + memory accounting (E4 §6.G, accept §7).
//!
//! Deterministic ladder driven by observed pressure (cache misses that
//! required decode, decode latency, cache fullness):
//!
//! ```text
//! Full → ReduceWindow → HalfFps → QuarterRes → PauseAhead
//! ```
//!
//! - `ReduceWindow`: shrink decode-ahead/behind window.
//! - `HalfFps`: present at half the target fps.
//! - `QuarterRes`: render at quarter resolution (QualityTier::Quarter).
//! - `PauseAhead`: decode-ahead paused (decode only on demand).
//!
//! Recovery is manual/slow — `relax()` steps down one level per call so
//! oscillation is bounded. Every transition emits a warning string +
//! stats counters (accept §7: "emits warnings/stats"). Overlays are
//! NEVER disabled by the ladder (parity-protect default).

use crate::document::PreviewConfig;

/// Ladder rungs, ascending severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DegradeLevel {
    Full = 0,
    ReduceWindow = 1,
    HalfFps = 2,
    QuarterRes = 3,
    PauseAhead = 4,
}

/// Pressure signals the session feeds the controller.
#[derive(Debug, Clone, Copy, Default)]
pub struct PressureSample {
    /// This frame required a fresh decode (cache miss).
    pub decoded: bool,
    /// Decode+compose latency for the frame, ms.
    pub latency_ms: u64,
    /// Cache occupancy ratio 0..=1.
    pub cache_fill: f64,
}

#[derive(Debug)]
pub struct DegradeController {
    config: PreviewConfig,
    level: DegradeLevel,
    /// Consecutive pressured samples before stepping up.
    pressure_streak: u32,
    /// Consecutive clean samples before `relax()` may step down.
    clean_streak: u32,
    /// Transition log (warnings surfaced to the session/events).
    transitions: Vec<String>,
    pub degraded_frames: u64,
}

/// Step up after this many consecutive pressured samples.
const PRESSURE_STREAK_UP: u32 = 3;
/// Step down after this many consecutive clean samples (via relax()).
const CLEAN_STREAK_DOWN: u32 = 30;

impl DegradeController {
    pub fn new(config: &PreviewConfig) -> Self {
        DegradeController {
            config: config.clone(),
            level: DegradeLevel::Full,
            pressure_streak: 0,
            clean_streak: 0,
            transitions: Vec::new(),
            degraded_frames: 0,
        }
    }

    pub fn level(&self) -> DegradeLevel {
        self.level
    }

    /// Effective output fps under the ladder (HalfFps halves it).
    pub fn effective_fps(&self, base_fps: u32) -> u32 {
        let base = if self.config.target_fps > 0 { self.config.target_fps } else { base_fps };
        match self.level {
            DegradeLevel::HalfFps | DegradeLevel::QuarterRes | DegradeLevel::PauseAhead => {
                (base / 2).max(1)
            }
            _ => base.max(1),
        }
    }

    /// Decode-ahead window seconds under the ladder.
    pub fn decode_ahead_seconds(&self) -> f64 {
        match self.level {
            DegradeLevel::ReduceWindow => self.config.decode_ahead_seconds * 0.5,
            DegradeLevel::PauseAhead => 0.0,
            _ => self.config.decode_ahead_seconds,
        }
    }

    pub fn decode_behind_seconds(&self) -> f64 {
        match self.level {
            DegradeLevel::ReduceWindow => self.config.decode_behind_seconds * 0.5,
            _ => self.config.decode_behind_seconds,
        }
    }

    /// Cache quality tier the session should request/render at.
    pub fn quality_tier(&self) -> crate::preview::QualityTier {
        match self.level {
            DegradeLevel::QuarterRes => crate::preview::QualityTier::Quarter,
            DegradeLevel::HalfFps => crate::preview::QualityTier::Half,
            _ => crate::preview::QualityTier::Full,
        }
    }

    /// Feed one frame's pressure sample; may step the ladder up.
    /// Returns a warning string on transition.
    pub fn observe(&mut self, sample: PressureSample) -> Option<String> {
        let pressured = sample.decoded
            || sample.latency_ms > 250
            || sample.cache_fill > 0.9;
        if pressured {
            self.pressure_streak += 1;
            self.clean_streak = 0;
        } else {
            self.clean_streak += 1;
            self.pressure_streak = 0;
        }
        if self.pressure_streak >= PRESSURE_STREAK_UP
            && self.level < DegradeLevel::PauseAhead
        {
            return self.step_up();
        }
        // Auto step-down only after a long clean run AND never above Full.
        if self.clean_streak >= CLEAN_STREAK_DOWN && self.level > DegradeLevel::Full {
            self.clean_streak = 0;
            return self.step_down();
        }
        None
    }

    /// Manual de-escalation (e.g. user raised quality preference).
    pub fn relax(&mut self) -> Option<String> {
        self.step_down()
    }

    /// Transition log for stats/events.
    pub fn transitions(&self) -> &[String] {
        &self.transitions
    }

    fn step_up(&mut self) -> Option<String> {
        self.level = match self.level {
            DegradeLevel::Full => DegradeLevel::ReduceWindow,
            DegradeLevel::ReduceWindow => DegradeLevel::HalfFps,
            DegradeLevel::HalfFps => DegradeLevel::QuarterRes,
            DegradeLevel::QuarterRes => DegradeLevel::PauseAhead,
            DegradeLevel::PauseAhead => DegradeLevel::PauseAhead,
        };
        self.pressure_streak = 0;
        self.push(format!("preview degrade → {:?} (pressure)", self.level))
    }

    fn step_down(&mut self) -> Option<String> {
        self.level = match self.level {
            DegradeLevel::Full => DegradeLevel::Full,
            DegradeLevel::ReduceWindow => DegradeLevel::Full,
            DegradeLevel::HalfFps => DegradeLevel::ReduceWindow,
            DegradeLevel::QuarterRes => DegradeLevel::HalfFps,
            DegradeLevel::PauseAhead => DegradeLevel::QuarterRes,
        };
        self.push(format!("preview degrade → {:?} (recover)", self.level))
    }

    fn push(&mut self, msg: String) -> Option<String> {
        self.transitions.push(msg.clone());
        Some(msg)
    }
}

/// Clamp/validate a [`PreviewConfig`] — ranges per accept §3.
/// Returns (clamped config, warnings). Invalid `resolution` strings fall
/// back to `"auto"` with a warning (enum-ish field, never a hard error —
/// preview hints must not break document load).
pub fn validate_config(cfg: &PreviewConfig) -> (PreviewConfig, Vec<String>) {
    let mut out = cfg.clone();
    let mut warnings = Vec::new();
    match out.resolution.as_str() {
        "full" | "half" | "quarter" | "auto" => {}
        other => {
            warnings.push(format!("preview.resolution '{other}' unknown — using 'auto'"));
            out.resolution = "auto".into();
        }
    }
    if out.target_fps == 0 || out.target_fps > 240 {
        warnings.push(format!("preview.targetFps {} out of range — clamped to 30", out.target_fps));
        out.target_fps = 30;
    }
    if out.max_cached_frames == 0 {
        warnings.push("preview.maxCachedFrames 0 — clamped to 1".into());
        out.max_cached_frames = 1;
    }
    if out.max_cache_mb == 0 {
        warnings.push("preview.maxCacheMb 0 — clamped to 16".into());
        out.max_cache_mb = 16;
    }
    if !(0.0..=30.0).contains(&out.decode_ahead_seconds) {
        warnings.push(format!(
            "preview.decodeAheadSeconds {} out of range — clamped to 2.0",
            out.decode_ahead_seconds
        ));
        out.decode_ahead_seconds = 2.0;
    }
    if !(0.0..=30.0).contains(&out.decode_behind_seconds) {
        warnings.push(format!(
            "preview.decodeBehindSeconds {} out of range — clamped to 1.0",
            out.decode_behind_seconds
        ));
        out.decode_behind_seconds = 1.0;
    }
    (out, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ladder_steps_up_on_pressure_and_recovers() {
        let cfg = PreviewConfig::default();
        let mut d = DegradeController::new(&cfg);
        assert_eq!(d.level(), DegradeLevel::Full);
        for _ in 0..3 {
            d.observe(PressureSample { decoded: true, latency_ms: 0, cache_fill: 0.0 });
        }
        // 3 pressured samples → step up once (streak resets).
        assert!(d.level() > DegradeLevel::Full || d.transitions().len() >= 1);
        // Force to top then relax down.
        for _ in 0..10 {
            d.observe(PressureSample { decoded: true, latency_ms: 999, cache_fill: 1.0 });
        }
        assert_eq!(d.level(), DegradeLevel::PauseAhead);
        assert_eq!(d.decode_ahead_seconds(), 0.0);
        let w = d.relax().unwrap();
        assert!(w.contains("QuarterRes"));
        assert_eq!(d.level(), DegradeLevel::QuarterRes);
        assert_eq!(d.quality_tier(), crate::preview::QualityTier::Quarter);
    }

    #[test]
    fn clean_samples_eventually_recover() {
        let cfg = PreviewConfig::default();
        let mut d = DegradeController::new(&cfg);
        for _ in 0..3 {
            d.observe(PressureSample { decoded: true, latency_ms: 0, cache_fill: 0.0 });
        }
        let lvl_after_pressure = d.level();
        for _ in 0..CLEAN_STREAK_DOWN {
            d.observe(PressureSample::default());
        }
        assert!(d.level() < lvl_after_pressure || lvl_after_pressure == DegradeLevel::Full);
    }

    #[test]
    fn validate_config_clamps() {
        let mut cfg = PreviewConfig::default();
        cfg.resolution = "bogus".into();
        cfg.target_fps = 0;
        cfg.decode_ahead_seconds = -1.0;
        let (out, warnings) = validate_config(&cfg);
        assert_eq!(out.resolution, "auto");
        assert_eq!(out.target_fps, 30);
        assert_eq!(out.decode_ahead_seconds, 2.0);
        assert!(warnings.len() >= 3);
    }

    #[test]
    fn preview_config_excluded_from_rev() {
        // D-E4-1/D4: preview.* must not bump document_rev.
        let mut doc = crate::document::RenderDocument {
            schema_version: 1,
            project_id: None,
            source: Default::default(),
            canvas: crate::document::Canvas { width: 64, height: 64, fps: 30, background: "#000".into() },
            timeline: crate::document::RenderTimeline { duration_ms: 1000, segments: vec![] },
            tracks: Default::default(),
            export: Default::default(),
            preview: Default::default(),
        };
        let r0 = doc.revision();
        doc.preview.enabled = true;
        doc.preview.max_cached_frames = 999;
        doc.preview.low_latency_scrub = false;
        assert_eq!(doc.revision(), r0, "preview.* is not pixel-affecting");
    }
}
