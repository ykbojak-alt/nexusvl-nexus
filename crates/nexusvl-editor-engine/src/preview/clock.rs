//! [`PlaybackClock`] — deterministic preview transport state machine
//! (E4 §6.C, accept §4).
//!
//! States: `idle|ready|playing|paused|scrubbing|seeking|error`.
//! Commands: open/play/pause/seek/scrub/step/close. Every target-changing
//! command bumps a **generation** token — stale decode/render jobs keyed
//! to an older generation are dropped by the session/scheduler.

use serde::{Deserialize, Serialize};

/// Transport state (accept §4 — exact set, order irrelevant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockState {
    Idle,
    Ready,
    Playing,
    Paused,
    Scrubbing,
    Seeking,
    Error,
}

/// Events emitted by the clock; the session wraps/forwards them.
#[derive(Debug, Clone, PartialEq)]
pub enum PlaybackEvent {
    StateChanged { from: ClockState, to: ClockState },
    /// Playhead moved (tick advance or completed seek/scrub).
    TimeUpdated { out_ms: i64 },
    /// A new generation started — jobs below it are stale.
    GenerationAdvanced { generation: u64 },
}

/// Output-timeline playback clock. Wall-clock `tick` advances `position`
/// only while `Playing`; scrub/seek do not advance until completed.
#[derive(Debug)]
pub struct PlaybackClock {
    state: ClockState,
    /// Current output playhead, ms.
    position_ms: i64,
    /// Playback rate multiplier (play only).
    rate: f64,
    duration_ms: i64,
    generation: u64,
    /// State to return to when a pending seek/scrub completes.
    resume: Option<ClockState>,
    events: Vec<PlaybackEvent>,
}

impl Default for PlaybackClock {
    fn default() -> Self {
        PlaybackClock {
            state: ClockState::Idle,
            position_ms: 0,
            rate: 1.0,
            duration_ms: 0,
            generation: 0,
            resume: None,
            events: Vec::new(),
        }
    }
}

impl PlaybackClock {
    pub fn state(&self) -> ClockState {
        self.state
    }

    pub fn position_ms(&self) -> i64 {
        self.position_ms
    }

    pub fn rate(&self) -> f64 {
        self.rate
    }

    pub fn duration_ms(&self) -> i64 {
        self.duration_ms
    }

    /// Generation token — scheduler/cache-stale checks compare against it.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Open a timeline of `duration_ms`; lands in `Ready` at t=0.
    pub fn open(&mut self, duration_ms: i64) {
        self.duration_ms = duration_ms.max(0);
        self.position_ms = 0;
        self.rate = 1.0;
        self.generation += 1;
        self.set_state(ClockState::Ready);
        self.events.push(PlaybackEvent::GenerationAdvanced { generation: self.generation });
    }

    /// `play(rate)` — resumes from Ready/Paused/Scrubbing/Seeking-end;
    /// while already Playing updates the rate.
    pub fn play(&mut self, rate: f64) -> Result<(), String> {
        if self.state == ClockState::Idle || self.state == ClockState::Error {
            return Err(format!("cannot play from {:?}", self.state));
        }
        // Sign-preserving magnitude clamp (W-070.24): negative rates are
        // reverse shuttle; |rate| < 0.1 snaps to ±0.1, 0 → +0.1 forward.
        let mag = rate.abs().clamp(0.1, 8.0);
        self.rate = if rate < 0.0 { -mag } else { mag };
        match self.state {
            ClockState::Ready | ClockState::Paused => self.set_state(ClockState::Playing),
            ClockState::Scrubbing | ClockState::Seeking => {
                // Finish the pending jump immediately, then play.
                self.finish_jump();
                self.set_state(ClockState::Playing);
            }
            ClockState::Playing => {}
            ClockState::Idle | ClockState::Error => unreachable!(),
        }
        Ok(())
    }

    pub fn pause(&mut self) {
        if self.state == ClockState::Playing {
            self.set_state(ClockState::Paused);
        }
    }

    /// Absolute seek to output ms. Bumps generation; state → Seeking.
    /// Call [`finish_seek`](Self::finish_seek) when the target frame lands.
    pub fn seek(&mut self, out_ms: i64) {
        self.jump_to(out_ms, ClockState::Seeking);
    }

    /// Scrub to output ms — same mechanics as seek but state `Scrubbing`
    /// (UI may distinguish; scheduler treats identically).
    pub fn scrub(&mut self, out_ms: i64) {
        self.jump_to(out_ms, ClockState::Scrubbing);
    }

    /// Step `delta_frames` output frames at `fps`.
    pub fn step(&mut self, delta_frames: i64, fps: u32) -> Result<(), String> {
        if self.state == ClockState::Idle || self.state == ClockState::Error {
            return Err(format!("cannot step from {:?}", self.state));
        }
        // Frame-exact ms: 30 frames @30fps = exactly 1000ms (integer
        // 1000/30 would drift to 990).
        let delta_ms = (delta_frames as f64 * 1000.0 / fps.max(1) as f64).round() as i64;
        let target = (self.position_ms + delta_ms).clamp(0, self.duration_ms);
        self.jump_to(target, ClockState::Seeking);
        Ok(())
    }

    /// Advance playhead by `dt_ms` wall time. Only advances while Playing;
    /// clamps at either end → Paused (negative rate walks back to 0,
    /// W-070.24 reverse shuttle).
    pub fn tick(&mut self, dt_ms: i64) {
        if self.state != ClockState::Playing || self.rate == 0.0 {
            return;
        }
        let next = self.position_ms + (dt_ms as f64 * self.rate) as i64;
        if self.rate > 0.0 && next >= self.duration_ms {
            self.position_ms = self.duration_ms;
            self.set_state(ClockState::Paused);
        } else if self.rate < 0.0 && next <= 0 {
            self.position_ms = 0;
            self.set_state(ClockState::Paused);
        } else {
            self.position_ms = next.clamp(0, self.duration_ms.max(0));
        }
        self.events.push(PlaybackEvent::TimeUpdated { out_ms: self.position_ms });
    }

    /// A seek/scrub/step target frame is ready — leave the transient state.
    /// Returns to Playing iff playback was active before the jump.
    pub fn finish_seek(&mut self) {
        self.finish_jump();
    }

    /// Close the session transport — back to Idle, generation bumped.
    pub fn close(&mut self) {
        self.position_ms = 0;
        self.rate = 1.0;
        self.resume = None;
        self.generation += 1;
        self.set_state(ClockState::Idle);
        self.events.push(PlaybackEvent::GenerationAdvanced { generation: self.generation });
    }

    /// Put the clock into Error with a message (session wraps it).
    pub fn fail(&mut self) {
        self.set_state(ClockState::Error);
    }

    fn jump_to(&mut self, out_ms: i64, to: ClockState) {
        let clamped = out_ms.clamp(0, self.duration_ms.max(0));
        // Only the *first* jump in a burst records the resume state —
        // rapid scrub→scrub must not lose the original Playing intent.
        if !matches!(self.state, ClockState::Seeking | ClockState::Scrubbing) {
            self.resume = Some(match self.state {
                ClockState::Playing => ClockState::Playing,
                ClockState::Paused => ClockState::Paused,
                _ => ClockState::Ready,
            });
        }
        self.position_ms = clamped;
        self.generation += 1;
        self.set_state(to);
        self.events.push(PlaybackEvent::GenerationAdvanced { generation: self.generation });
        self.events.push(PlaybackEvent::TimeUpdated { out_ms: clamped });
    }

    fn finish_jump(&mut self) {
        if matches!(self.state, ClockState::Seeking | ClockState::Scrubbing) {
            let to = self.resume.take().unwrap_or(ClockState::Ready);
            self.set_state(to);
        }
    }

    fn set_state(&mut self, to: ClockState) {
        if self.state != to {
            let from = self.state;
            self.state = to;
            self.events.push(PlaybackEvent::StateChanged { from, to });
        }
    }

    /// Drain pending events (session forwards them).
    pub fn drain_events(&mut self) -> Vec<PlaybackEvent> {
        std::mem::take(&mut self.events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_play_pause_tick() {
        let mut c = PlaybackClock::default();
        c.open(1000);
        assert_eq!(c.state(), ClockState::Ready);
        c.play(1.0).unwrap();
        assert_eq!(c.state(), ClockState::Playing);
        c.tick(100);
        assert_eq!(c.position_ms(), 100);
        c.pause();
        assert_eq!(c.state(), ClockState::Paused);
        c.tick(100);
        assert_eq!(c.position_ms(), 100, "paused clock does not advance");
        c.play(2.0).unwrap();
        c.tick(100);
        assert_eq!(c.position_ms(), 300, "rate 2.0 advances 200ms");
    }

    #[test]
    fn seek_bumps_generation_and_resumes_playing() {
        let mut c = PlaybackClock::default();
        c.open(10_000);
        c.play(1.0).unwrap();
        let g0 = c.generation();
        c.seek(2000);
        assert_eq!(c.state(), ClockState::Seeking);
        assert_eq!(c.position_ms(), 2000);
        assert!(c.generation() > g0);
        c.finish_seek();
        assert_eq!(c.state(), ClockState::Playing, "resume intent preserved");
    }

    #[test]
    fn scrub_burst_last_target_wins() {
        let mut c = PlaybackClock::default();
        c.open(10_000);
        c.scrub(100);
        c.scrub(500);
        c.scrub(900);
        assert_eq!(c.position_ms(), 900);
        let g = c.generation();
        assert!(g >= 4, "open + 3 scrubs bumped generation");
        c.finish_seek();
        assert_eq!(c.state(), ClockState::Ready);
    }

    #[test]
    fn step_moves_by_frames() {
        let mut c = PlaybackClock::default();
        c.open(10_000);
        c.step(30, 30).unwrap();
        assert_eq!(c.position_ms(), 1000);
        c.step(-15, 30).unwrap();
        assert_eq!(c.position_ms(), 500);
        c.step(9999, 30).unwrap();
        assert_eq!(c.position_ms(), 10_000, "clamped to duration");
    }

    #[test]
    fn play_before_open_errors() {
        let mut c = PlaybackClock::default();
        assert!(c.play(1.0).is_err());
        assert!(c.step(1, 30).is_err());
    }

    #[test]
    fn reverse_rate_walks_backward_and_stops_at_zero() {
        let mut c = PlaybackClock::default();
        c.open(10_000);
        c.seek(5000);
        c.finish_seek();
        c.play(-2.0).unwrap();
        assert_eq!(c.state(), ClockState::Playing);
        assert_eq!(c.rate(), -2.0);
        c.tick(500); // -2.0 × 500ms = -1000ms
        assert_eq!(c.position_ms(), 4000);
        // Clamp at 0 → pause, never negative.
        for _ in 0..10 {
            c.tick(500);
        }
        assert_eq!(c.position_ms(), 0);
        assert_eq!(c.state(), ClockState::Paused);
    }

    #[test]
    fn play_rate_sign_and_magnitude_clamp() {
        let mut c = PlaybackClock::default();
        c.open(10_000);
        c.play(-0.01).unwrap();
        assert_eq!(c.rate(), -0.1, "tiny negative snaps to -0.1");
        c.play(-99.0).unwrap();
        assert_eq!(c.rate(), -8.0, "magnitude caps at 8");
        c.play(0.0).unwrap();
        assert_eq!(c.rate(), 0.1, "zero falls back to forward crawl");
    }

    #[test]
    fn close_resets() {
        let mut c = PlaybackClock::default();
        c.open(5000);
        c.play(1.0).unwrap();
        c.close();
        assert_eq!(c.state(), ClockState::Idle);
        assert_eq!(c.position_ms(), 0);
    }
}
