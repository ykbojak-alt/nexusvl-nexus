//! Preview audio bus (W-070-E4P-AUDIO) — mixed f32 PCM for output
//! timeline windows, parity with `export`'s audio path.
//!
//! Same seam as video: [`crate::timeline::resolve_clips`] /
//! [`crate::timeline::clips_at`] resolve `tracks.layers[].clips[]` onto
//! the output timeline; the screen bed follows the same
//! [`crate::compositor::SegmentResolver`] keep-ranges export trims by.
//!
//! Mix model (mirrors `export/layers.rs` + `build_argv` amix):
//! - **Screen bed** — segment-mapped source audio at unity gain, gated
//!   by `export.effective_audio_mode() != "none"` (export's `has_audio`).
//! - **Camera bed** — `src = out + camera.offset_ms`, gated by
//!   `tracks.camera.enabled`. NOTE: export does NOT mix camera audio
//!   today — preview plays it and warns once (parity gap flagged for
//!   owner; see wave report).
//! - **Layer clips** — `LayerKind::Audio` plans only (capped upstream by
//!   the shared `apply_layer_caps`): `muted` excluded, `gainDb` →
//!   `10^(db/20)` wins over linear `volume` (ffmpeg `volume=dB`
//!   semantics), linear `afade`-equivalent ramps on the OUTPUT clip
//!   span, `speed != 1` via linear-interpolation resample (export uses
//!   chained `atempo` — higher quality; documented approximation).
//! - Sum → hard clamp ±1.0 with `clipped_samples` count (export's
//!   `alimiter=0.95` is a lookahead limiter; preview approximates).
//!
//! Decode: [`AudioDecoder`] trait — [`FfmpegAudioDecoder`] spawns
//! `ffmpeg -ss/-t -f f32le -ac 2 -ar 48000` per span; tests inject
//! synthetic PCM. [`PcmSource`] caches decoded 250 ms blocks per
//! source (LRU) so per-frame pulls during playback amortize spawns.
//!
//! Pull-based and deterministic: `mix(t0,t1)` is a pure function of
//! the window — safe to call in any order, repeatedly, from the host
//! render loop ("loop-safe").

use crate::compositor::SegmentResolver;
use crate::error::{EngineError, Result};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

/// Fixed mix rate — matches export's `aformat=sample_rates=48000`.
pub const SAMPLE_RATE: u32 = 48_000;
/// Decode granularity per source (block-cache unit).
const BLOCK_MS: i64 = 250;
/// Blocks kept per source (12 s of audio @ 250 ms).
const BLOCK_CACHE_MAX: usize = 48;

/// Interleaved stereo f32 PCM for one output-timeline window.
#[derive(Debug, Clone)]
pub struct AudioWindow {
    pub sample_rate: u32,
    /// Interleaved L,R — always `frames() * 2` long.
    pub samples: Vec<f32>,
    /// Window edges on the output timeline (ms; fractional at frame
    /// boundaries — e.g. 33.333 ms @30fps).
    pub t0_ms: f64,
    pub t1_ms: f64,
    /// Samples that hit the ±1.0 clamp (diagnostic; see module docs).
    pub clipped_samples: u32,
}

impl AudioWindow {
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    /// Silent window (no audio bus or empty range).
    pub fn silence(sample_rate: u32, t0_ms: f64, t1_ms: f64) -> Self {
        let frames = (((t1_ms - t0_ms).max(0.0)) * sample_rate as f64 / 1000.0).round() as usize;
        AudioWindow {
            sample_rate,
            samples: vec![0.0; frames * 2],
            t0_ms,
            t1_ms,
            clipped_samples: 0,
        }
    }
}

/// Decode one source's audio span. Implementations return interleaved
/// stereo f32 @ [`SAMPLE_RATE`]; short reads at EOF are fine (the mixer
/// zero-pads), longer reads are truncated.
pub trait AudioDecoder: Send {
    fn decode_span(&mut self, src_ms: i64, dur_ms: i64) -> Result<Vec<f32>>;
}

/// Boxed decoders are themselves decoders.
impl AudioDecoder for Box<dyn AudioDecoder> {
    fn decode_span(&mut self, src_ms: i64, dur_ms: i64) -> Result<Vec<f32>> {
        (**self).decode_span(src_ms, dur_ms)
    }
}

/// Caller-supplied decoder for one media-layer source file — mirrors
/// [`crate::preview::session::LayerDecoderSpec`] for the audio axis.
pub struct AudioDecoderSpec {
    /// Project-relative `ClipSource.file` the audio clips reference.
    pub file: String,
    pub decoder: Box<dyn AudioDecoder>,
    /// The ffmpeg audio chain this decoder runs (the clip's applied
    /// audio effect packages, W-075). `None` = a straight decode.
    pub effect_chain: Option<String>,
}

/// Everything a host can inject for the audio bus.
#[derive(Default)]
pub struct AudioDecoderSet {
    /// Screen-track source audio (subject to `audioPolicy`).
    pub screen: Option<Box<dyn AudioDecoder>>,
    /// Camera-track source audio (preview-only today — see module docs).
    pub camera: Option<Box<dyn AudioDecoder>>,
    /// Per-file decoders for `LayerKind::Audio` clip sources.
    pub layers: Vec<AudioDecoderSpec>,
}

/// ffmpeg-backed audio decoder:
/// `ffmpeg -ss <src> -t <dur> -i <file> -vn -f f32le -ac 2 -ar 48000
/// pipe:1` per call. Input-side `-ss` before `-i` for fast seek;
/// audio decodes are sample-accurate.
pub struct FfmpegAudioDecoder {
    ffmpeg: PathBuf,
    input: PathBuf,
    /// ffmpeg audio filter chain applied while decoding (the clip's
    /// applied audio effect packages, W-075). Empty = straight decode.
    chain: Option<String>,
}

impl FfmpegAudioDecoder {
    pub fn new(ffmpeg: impl Into<PathBuf>, input: impl Into<PathBuf>) -> Self {
        FfmpegAudioDecoder {
            ffmpeg: ffmpeg.into(),
            input: input.into(),
            chain: None,
        }
    }

    /// A decoder that runs the source through an ffmpeg audio filter
    /// chain - the preview's way of making an applied audio effect
    /// audible (the export builds the same chain).
    pub fn new_with_chain(
        ffmpeg: impl Into<PathBuf>,
        input: impl Into<PathBuf>,
        chain: impl Into<String>,
    ) -> Self {
        FfmpegAudioDecoder {
            ffmpeg: ffmpeg.into(),
            input: input.into(),
            chain: Some(chain.into()),
        }
    }
}

impl AudioDecoder for FfmpegAudioDecoder {
    fn decode_span(&mut self, src_ms: i64, dur_ms: i64) -> Result<Vec<f32>> {
        let dur_ms = dur_ms.max(0);
        if dur_ms == 0 {
            return Ok(Vec::new());
        }
        let secs = src_ms.max(0) as f64 / 1000.0;
        let dur_s = dur_ms as f64 / 1000.0;
        let mut cmd = std::process::Command::new(&self.ffmpeg);
        cmd.args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-ss", &format!("{secs:.3}"),
            "-t", &format!("{dur_s:.3}"),
            "-i", &self.input.display().to_string(),
            "-vn",
        ]);
        if let Some(chain) = &self.chain {
            if !chain.trim().is_empty() {
                cmd.args(["-af", chain]);
            }
        }
        cmd.args(["-f", "f32le", "-ac", "2", "-ar", "48000", "pipe:1"]);
        crate::no_window(&mut cmd);
        let out = cmd
            .output()
            .map_err(|e| EngineError::Media(format!("ffmpeg spawn: {e}")))?;
        if !out.status.success() {
            return Err(EngineError::Media(format!(
                "audio decode failed at {src_ms}ms+{dur_ms}ms: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        // f32le interleaved stereo → native f32 vec.
        let mut v = Vec::with_capacity(out.stdout.len() / 4);
        for c in out.stdout.chunks_exact(4) {
            v.push(f32::from_le_bytes([c[0], c[1], c[2], c[3]]));
        }
        Ok(v)
    }
}

/// Per-source decode cache: 250 ms blocks, LRU-capped, error-deduped.
/// `pub(crate)` — constructed by `PreviewSession`, tested in-module.
pub(crate) struct PcmSource {
    decoder: Box<dyn AudioDecoder>,
    rate: u32,
    blocks: HashMap<i64, Vec<f32>>,
    lru: VecDeque<i64>,
    /// Deduped decode-error strings (surfaced once per unique error).
    errors: Vec<String>,
    error_keys: HashSet<String>,
}

impl PcmSource {
    pub(crate) fn new(decoder: Box<dyn AudioDecoder>, rate: u32) -> Self {
        PcmSource {
            decoder,
            rate,
            blocks: HashMap::new(),
            lru: VecDeque::new(),
            errors: Vec::new(),
            error_keys: HashSet::new(),
        }
    }

    fn block_frames(&self) -> i64 {
        (BLOCK_MS as f64 * self.rate as f64 / 1000.0) as i64
    }

    fn record_error(&mut self, key: &str) {
        if self.error_keys.insert(key.to_string()) {
            self.errors.push(format!("audio decode failed: {key}"));
        }
    }

    /// Ensure block `b` (covering source ms `[b*BLOCK_MS, (b+1)*BLOCK_MS)`)
    /// is decoded. Decode errors degrade to a silent block + recorded
    /// warning — one bad file must not kill the whole mix. Blocks fully
    /// before source t=0 are silence (negative seeks = before media).
    fn ensure_block(&mut self, b: i64) {
        if self.blocks.contains_key(&b) {
            return;
        }
        if b < 0 {
            self.blocks.insert(b, Vec::new());
        } else {
            match self.decoder.decode_span(b * BLOCK_MS, BLOCK_MS) {
                Ok(samples) => {
                    self.blocks.insert(b, samples);
                }
                Err(e) => {
                    self.record_error(&e.to_string());
                    self.blocks.insert(b, Vec::new());
                }
            }
        }
        self.lru.push_back(b);
        while self.lru.len() > BLOCK_CACHE_MAX {
            if let Some(old) = self.lru.pop_front() {
                self.blocks.remove(&old);
            }
        }
    }

    /// Interleaved stereo samples covering `[src_ms, src_ms+dur_ms)` —
    /// exactly `frames_for(dur_ms)` frames, zero-padded past EOF.
    /// Sample `i` of the result sits at source time `src_ms + i*1000/rate`.
    fn span(&mut self, src_ms: i64, dur_ms: i64) -> Result<Vec<f32>> {
        let rate = self.rate;
        let want = ((dur_ms.max(0)) as f64 * rate as f64 / 1000.0).round() as usize;
        let mut out = vec![0f32; want * 2];
        if want == 0 {
            return Ok(out);
        }
        // Frame index of src_ms on the rate grid (48k: 1 ms = 48 frames).
        let first = src_ms * rate as i64 / 1000;
        let bf = self.block_frames();
        let mut j = 0usize;
        while j < want {
            let g = first + j as i64;
            let b = g.div_euclid(bf);
            let off = g.rem_euclid(bf) as usize;
            if self.blocks.contains_key(&b) {
                // LRU touch.
                if let Some(pos) = self.lru.iter().position(|&x| x == b) {
                    self.lru.remove(pos);
                    self.lru.push_back(b);
                }
            } else {
                self.ensure_block(b);
            }
            let blk = &self.blocks[&b];
            let take = (bf as usize - off).min(want - j);
            for k in 0..take {
                let si = (off + k) * 2;
                if si + 1 < blk.len() {
                    out[(j + k) * 2] = blk[si];
                    out[(j + k) * 2 + 1] = blk[si + 1];
                }
            }
            j += take;
        }
        Ok(out)
    }
}

/// One layer audio clip resolved onto the output timeline.
/// `pub(crate)` — built by `PreviewSession::assemble`.
#[derive(Clone)]
pub(crate) struct ClipBed {
    /// Index into `AudioMixer::sources`.
    pub src: usize,
    pub src_in_ms: i64,
    pub out_start_ms: f64,
    pub out_end_ms: f64,
    /// Visibility end: `out_end` + crossfade-out extension (E5).
    pub vis_end_ms: f64,
    /// Edge transitions (clamped by the clip resolver).
    pub transition_in: Option<crate::document::ClipTransition>,
    pub transition_out: Option<crate::document::ClipTransition>,
    /// Source ms advanced per output ms (`speed`).
    pub speed: f64,
    pub gain: f64,
    /// A keyframed level: the track **replaces** the static gain, exactly as
    /// the export's `volume=volume='…':eval=frame` replaces the static one.
    /// `None` — the static gain stands.
    pub gain_track: Option<crate::keyframes::KeyframeTrack>,
    /// The track holds decibels (`gainDb`) rather than a linear factor.
    pub gain_track_is_db: bool,
    pub fade_in_ms: i64,
    pub fade_out_ms: i64,
}

/// The preview audio bus: screen/camera beds + layer clip beds summed
/// into interleaved f32 stereo windows. `pub(crate)` — the session owns
/// it; hosts interact via `PreviewSession::audio_*`.
pub(crate) struct AudioMixer {
    rate: u32,
    sources: Vec<PcmSource>,
    /// Screen bed: source index + segment keep-ranges (export parity).
    screen_src: Option<usize>,
    screen_resolver: Option<SegmentResolver>,
    /// Camera bed: source index; src_ms = out_ms + offset (video parity).
    camera_src: Option<usize>,
    camera_offset_ms: i64,
    /// Layer audio clips (already cap-filtered, unmuted).
    clips: Vec<ClipBed>,
    /// Deduped warning strings surfaced to the session.
    warned: HashSet<String>,
    warnings: Vec<String>,
}

impl AudioMixer {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        rate: u32,
        sources: Vec<PcmSource>,
        screen_src: Option<usize>,
        screen_resolver: Option<SegmentResolver>,
        camera_src: Option<usize>,
        camera_offset_ms: i64,
        clips: Vec<ClipBed>,
    ) -> Self {
        AudioMixer {
            rate,
            sources,
            screen_src,
            screen_resolver,
            camera_src,
            camera_offset_ms,
            clips,
            warned: HashSet::new(),
            warnings: Vec::new(),
        }
    }

    /// Drain warnings accumulated since the last call (deduped).
    pub(crate) fn take_warnings(&mut self) -> Vec<String> {
        for s in &mut self.sources {
            for e in s.errors.drain(..) {
                if self.warned.insert(e.clone()) {
                    self.warnings.push(e);
                }
            }
        }
        std::mem::take(&mut self.warnings)
    }

    /// Mix `[t0_ms, t1_ms)` on the output timeline → interleaved f32
    /// stereo @ [`SAMPLE_RATE`]. Pure w.r.t. the window — loop-safe.
    pub(crate) fn mix(&mut self, t0_ms: f64, t1_ms: f64) -> Result<AudioWindow> {
        let rate = self.rate;
        let frames = (((t1_ms - t0_ms).max(0.0)) * rate as f64 / 1000.0).round() as usize;
        let mut out = vec![0f32; frames * 2];
        if frames == 0 {
            return Ok(AudioWindow {
                sample_rate: rate,
                samples: out,
                t0_ms,
                t1_ms,
                clipped_samples: 0,
            });
        }
        let k = rate as f64 / 1000.0; // output frames per ms

        // --- screen bed: per kept segment, 1:1 src↔out inside the plan ---
        if let (Some(src), Some(resolver)) = (self.screen_src, self.screen_resolver.as_ref()) {
            // Collect plan intersections first (immutable borrow of
            // resolver) — the span writes go through self.sources.
            let mut spans: Vec<(f64, f64, f64)> = Vec::new(); // (out_a, out_b, src_a)
            for plan in resolver.plans() {
                let a = (plan.out_start_ms as f64).max(t0_ms);
                let b = (plan.out_end_ms as f64).min(t1_ms);
                if b <= a {
                    continue;
                }
                let src_a = plan.src_start_ms as f64 + (a - plan.out_start_ms as f64);
                spans.push((a, b, src_a));
            }
            for (a, b, src_a) in spans {
                self.place_span(src, a, b, src_a, 1.0, t0_ms, k, None, &mut out)?;
            }
        }

        // --- camera bed: src = out + offset (no segment mapping) ---
        if let Some(src) = self.camera_src {
            self.place_span(src, t0_ms, t1_ms, t0_ms + self.camera_offset_ms as f64,
                1.0, t0_ms, k, None, &mut out)?;
        }

        // --- layer clips ---
        for bed in self.clips.clone() {
            let a = bed.out_start_ms.max(t0_ms);
            let b = bed.vis_end_ms.min(t1_ms);
            if b <= a {
                continue;
            }
            // src at output ms `a`: linear speed map from the clip anchor
            // (crossfade tails keep advancing past src_out — play-on,
            // same as export's extended atrim).
            let src_a = bed.src_in_ms as f64 + (a - bed.out_start_ms) * bed.speed;
            let g_in = bed.gain;
            let fi = bed.fade_in_ms;
            let fo = bed.fade_out_ms;
            let os = bed.out_start_ms;
            let oe = bed.out_end_ms;
            let tr_in = bed.transition_in;
            let tr_out = bed.transition_out;
            // The keyframed level, copied out for the closure.
            let gain_track = bed.gain_track.clone();
            let gain_track_is_db = bed.gain_track_is_db;
            let src_in = bed.src_in_ms as f64;
            let clip_speed = bed.speed;
            let gain = move |ms: f64| {
                // A keyframed level replaces the static gain (export
                // parity): the value is read on the CONTENT clock —
                // `content = (out_ms - clip_start) * speed + src_in` —
                // the same clock the export's expression walks.
                let mut g = match &gain_track {
                    Some(track) => {
                        let content_ms = src_in + (ms - os) * clip_speed;
                        let tick = crate::time::ms_to_ticks(content_ms.round() as i64);
                        let value = track.sample(tick).unwrap_or(0.0);
                        if gain_track_is_db {
                            10f64.powf(value / 20.0)
                        } else {
                            value
                        }
                    }
                    None => g_in,
                };
                if fi > 0 {
                    g *= ((ms - os) / fi as f64).clamp(0.0, 1.0);
                }
                if fo > 0 {
                    g *= ((oe - ms) / fo as f64).clamp(0.0, 1.0);
                }
                // E5 transitions — quarter-sine (equal-power) ramps,
                // preview mirror of export's afade curve=qsin.
                if let Some(t) = tr_in {
                    if t.duration_ms > 0 {
                        let p = ((ms - os) / t.duration_ms as f64).clamp(0.0, 1.0);
                        g *= (p * std::f64::consts::FRAC_PI_2).sin();
                    }
                }
                if let Some(t) = tr_out {
                    if t.duration_ms > 0 {
                        match t.kind {
                            // Dip: ramp down inside [oe-D, oe).
                            crate::document::TransitionKind::Dip => {
                                // Ramp down inside [oe-D, oe).
                                let p = ((oe - ms) / t.duration_ms as f64).clamp(0.0, 1.0);
                                g *= (p * std::f64::consts::FRAC_PI_2).sin();
                            }
                            // Every other kind (incl. spatial — audio
                            // has no spatial meaning): ramp down across
                            // the extended tail [oe, oe+D), same as
                            // export's afade on the extended atrim.
                            _ => {
                                let p = ((ms - oe) / t.duration_ms as f64).clamp(0.0, 1.0);
                                g *= (p * std::f64::consts::FRAC_PI_2).cos();
                            }
                        }
                    }
                }
                g
            };
            self.place_span(bed.src, a, b, src_a, bed.speed, t0_ms, k, Some(&gain), &mut out)?;
        }

        // --- sum → clamp (alimiter approximation) ---
        let mut clipped = 0u32;
        for s in out.iter_mut() {
            if *s > 1.0 {
                *s = 1.0;
                clipped += 1;
            } else if *s < -1.0 {
                *s = -1.0;
                clipped += 1;
            }
        }
        Ok(AudioWindow {
            sample_rate: rate,
            samples: out,
            t0_ms,
            t1_ms,
            clipped_samples: clipped,
        })
    }

    /// Mix one contribution into `out`: output range `[out_a, out_b)` ms
    /// reads source starting at `src_a` ms, advancing `ratio` source-ms
    /// per output-ms (clip `speed`; 1.0 for screen/camera beds).
    /// `gain_at` = per-output-ms gain (None → 1.0).
    #[allow(clippy::too_many_arguments)]
    fn place_span(
        &mut self,
        src: usize,
        out_a: f64,
        out_b: f64,
        src_a: f64,
        ratio: f64,
        t0_ms: f64,
        k: f64,
        gain_at: Option<&dyn Fn(f64) -> f64>,
        out: &mut [f32],
    ) -> Result<()> {
        let rate = self.rate;
        let frames = out.len() / 2;
        let n0 = ((out_a - t0_ms) * k).round().max(0.0) as usize;
        let n1 = (((out_b - t0_ms) * k).round() as usize).min(frames);
        if n1 <= n0 {
            return Ok(());
        }
        // Source ms advanced per output sample.
        let step_ms = ratio * 1000.0 / rate as f64;
        // Decode the source span covering every needed sample, with one
        // sample of headroom on each side for interpolation.
        let src_lo = src_a - step_ms;
        let src_hi = src_a + (n1 - n0) as f64 * step_ms + step_ms;
        let dec_ms = src_lo.floor() as i64;
        let dec_dur = ((src_hi.ceil() - src_lo.floor()) as i64).max(1);
        let pcm = self.sources[src].span(dec_ms, dec_dur)?;
        let base_ms = dec_ms as f64;
        for n in n0..n1 {
            // src ms at output sample n. Sample n sits at out_ms =
            // t0 + n/k; src advances `ratio` per out ms.
            let out_ms_n = t0_ms + n as f64 / k;
            let src_ms = src_a + (out_ms_n - out_a) * ratio;
            let pos = (src_ms - base_ms) * k;
            let (l, r) = sample_at(&pcm, pos);
            let g = gain_at.map(|f| f(out_ms_n)).unwrap_or(1.0);
            let oi = n * 2;
            out[oi] += (l * g) as f32;
            out[oi + 1] += (r * g) as f32;
        }
        Ok(())
    }
}

/// Linear-interpolated stereo sample at fractional frame `pos` in `pcm`
/// (interleaved f32). Out-of-range → silence.
fn sample_at(pcm: &[f32], pos: f64) -> (f64, f64) {
    if pos < 0.0 {
        return (0.0, 0.0);
    }
    let frames = pcm.len() / 2;
    let i0 = pos.floor() as usize;
    if i0 >= frames {
        return (0.0, 0.0);
    }
    let frac = (pos - i0 as f64) as f32;
    let a = i0 * 2;
    let l0 = pcm[a] as f64;
    let r0 = pcm[a + 1] as f64;
    if i0 + 1 >= frames {
        return (l0, r0);
    }
    let b = a + 2;
    (
        l0 + (pcm[b] as f64 - l0) * frac as f64,
        r0 + (pcm[b + 1] as f64 - r0) * frac as f64,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Constant-level stereo decoder — every span returns `level`.
    struct ConstDecoder {
        level: f32,
        calls: Vec<(i64, i64)>,
    }
    impl AudioDecoder for ConstDecoder {
        fn decode_span(&mut self, src_ms: i64, dur_ms: i64) -> Result<Vec<f32>> {
            self.calls.push((src_ms, dur_ms));
            let frames = (dur_ms.max(0) as f64 * SAMPLE_RATE as f64 / 1000.0).round() as usize;
            Ok(vec![self.level; frames * 2])
        }
    }

    /// Position-encoded decoder: frame n = n/1e7 (clamped) — lets tests
    /// verify WHICH source samples landed where.
    struct RampDecoder;
    impl AudioDecoder for RampDecoder {
        fn decode_span(&mut self, src_ms: i64, dur_ms: i64) -> Result<Vec<f32>> {
            let frames = (dur_ms.max(0) as f64 * SAMPLE_RATE as f64 / 1000.0).round() as usize;
            let base = src_ms * SAMPLE_RATE as i64 / 1000;
            let mut v = Vec::with_capacity(frames * 2);
            for i in 0..frames {
                let s = ((base + i as i64) as f32 / 1e7).clamp(-1.0, 1.0);
                v.push(s);
                v.push(s);
            }
            Ok(v)
        }
    }

    fn pcm_source(level: f32) -> PcmSource {
        PcmSource::new(Box::new(ConstDecoder { level, calls: Vec::new() }), SAMPLE_RATE)
    }

    fn clip_bed(src: usize, t0: f64, t1: f64, gain: f64) -> ClipBed {
        ClipBed {
            src,
            src_in_ms: 0,
            out_start_ms: t0,
            out_end_ms: t1,
            vis_end_ms: t1,
            transition_in: None,
            transition_out: None,
            speed: 1.0,
            gain,
            gain_track: None,
            gain_track_is_db: false,
            fade_in_ms: 0,
            fade_out_ms: 0,
        }
    }

    fn mixer_with(clips: Vec<ClipBed>) -> AudioMixer {
        AudioMixer::new(SAMPLE_RATE, vec![pcm_source(0.5)], None, None, None, 0, clips)
    }

    #[test]
    fn window_returns_expected_frame_count() {
        let mut m = mixer_with(vec![clip_bed(0, 0.0, 1000.0, 1.0)]);
        // 100 ms @48k = 4800 frames.
        let w = m.mix(0.0, 100.0).unwrap();
        assert_eq!(w.frames(), 4800);
        assert_eq!(w.samples.len(), 9600);
        assert_eq!(w.sample_rate, SAMPLE_RATE);
    }

    #[test]
    fn clip_samples_land_at_gain() {
        let mut m = mixer_with(vec![clip_bed(0, 0.0, 1000.0, 0.5)]);
        let w = m.mix(0.0, 100.0).unwrap();
        // ConstDecoder level 0.5 * gain 0.5 = 0.25 everywhere inside clip.
        assert!((w.samples[0] - 0.25).abs() < 1e-6, "{}", w.samples[0]);
        assert!((w.samples[100] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn clip_outside_window_is_silent() {
        let mut m = mixer_with(vec![clip_bed(0, 500.0, 1000.0, 1.0)]);
        let w = m.mix(0.0, 100.0).unwrap();
        assert!(w.samples.iter().all(|&s| s == 0.0), "clip starts at 500ms");
        let w2 = m.mix(500.0, 600.0).unwrap();
        assert!(w2.samples.iter().any(|&s| s != 0.0), "clip audible in window");
    }

    #[test]
    fn fades_ramp_gain() {
        let mut bed = clip_bed(0, 0.0, 1000.0, 1.0);
        bed.fade_in_ms = 100;
        bed.fade_out_ms = 100;
        let mut m = mixer_with(vec![bed]);
        // Mid-window (t≈500ms): past both ramps → full 0.5.
        let w = m.mix(400.0, 600.0).unwrap();
        assert!((w.samples[0] - 0.5).abs() < 0.02, "{}", w.samples[0]);
        // Window [0,100): fade-in ramps 0→~0.5.
        let w0 = m.mix(0.0, 100.0).unwrap();
        let first = w0.samples[0];
        let last = *w0.samples.last().unwrap();
        assert!(first < 0.05, "fade-in starts near 0: {first}");
        assert!(last > first, "fade-in ramps up: {first} → {last}");
        assert!(last < 0.5, "fade-in not complete at 100ms edge");
        // Fade-out tail: window [900,1000) ramps down.
        let w1 = m.mix(900.0, 1000.0).unwrap();
        let f0 = w1.samples[0];
        let f1 = *w1.samples.last().unwrap();
        assert!(f0 > f1, "fade-out ramps down: {f0} → {f1}");
        assert!(f1 < 0.05, "fade-out ends near 0: {f1}");
    }

    #[test]
    fn speed_halves_output_span() {
        // speed=2 → clip's src span covers half the output time.
        let mut bed = clip_bed(0, 0.0, 500.0, 1.0);
        bed.speed = 2.0;
        // src = 0 + (out - 0)*2 → out 0..500ms reads src 0..1000ms.
        let mut m = mixer_with(vec![bed]);
        let w = m.mix(0.0, 500.0).unwrap();
        assert!(w.samples.iter().all(|&s| (s - 0.5).abs() < 1e-6));
        let w2 = m.mix(500.0, 600.0).unwrap();
        assert!(w2.samples.iter().all(|&s| s == 0.0), "speed clip ends at 500ms out");
    }

    #[test]
    fn speed_resample_reads_correct_src_positions() {
        // RampDecoder: verify speed=2 actually consumes 2× source per out ms.
        let mut bed = clip_bed(0, 0.0, 100.0, 1.0);
        bed.speed = 2.0;
        bed.src_in_ms = 0;
        let mut m = AudioMixer::new(
            SAMPLE_RATE,
            vec![PcmSource::new(Box::new(RampDecoder), SAMPLE_RATE)],
            None, None, None, 0, vec![bed],
        );
        let w = m.mix(0.0, 100.0).unwrap();
        // Out sample n=0 → out_ms≈0 → src_ms≈0 → src frame ≈0 → ~0.0.
        // Out sample n=last → out_ms≈100 → src_ms≈200 → frame≈9600 → 9600/1e7≈0.00096.
        let first = w.samples[0];
        let last = *w.samples.last().unwrap();
        assert!(first < 0.0002, "start near src 0: {first}");
        assert!(last > 0.0005 && last < 0.002, "end near src 200ms: {last}");
    }

    #[test]
    fn multiple_clips_sum_and_clamp() {
        let mut m = AudioMixer::new(
            SAMPLE_RATE,
            vec![pcm_source(0.5), pcm_source(0.5)],
            None, None, None, 0,
            vec![clip_bed(0, 0.0, 1000.0, 1.0), clip_bed(1, 0.0, 1000.0, 2.0)],
        );
        let w = m.mix(0.0, 100.0).unwrap();
        // bed0: 0.5, bed1: 0.5*2.0=1.0 → sum 1.5 → clamped 1.0.
        assert_eq!(w.clipped_samples, (w.frames() * 2) as u32);
        assert!(w.samples.iter().all(|&s| s == 1.0));
    }

    #[test]
    fn screen_bed_follows_segment_plans() {
        use crate::timeline::SegmentPlan;
        // Two kept segments: out 0..500 → src 1000..1500; out 500..1000 → src 3000..3500.
        let resolver = SegmentResolver::new(vec![
            SegmentPlan { id: "a".into(), src_start_ms: 1000, src_end_ms: 1500, out_start_ms: 0, out_end_ms: 500 },
            SegmentPlan { id: "b".into(), src_start_ms: 3000, src_end_ms: 3500, out_start_ms: 500, out_end_ms: 1000 },
        ]);
        let mut m = AudioMixer::new(
            SAMPLE_RATE,
            vec![PcmSource::new(Box::new(RampDecoder), SAMPLE_RATE)],
            Some(0), Some(resolver), None, 0, vec![],
        );
        // Segment A covers out 0..500 → src 1000..1500ms → frames
        // 48000..72000 → samples ≈0.0048..0.0072.
        let wa = m.mix(0.0, 500.0).unwrap();
        assert!(wa.samples.iter().all(|&s| s > 0.004 && s < 0.008),
            "seg A src range: {}", wa.samples[0]);
        // Segment B covers out 500..1000 → src 3000..3500ms → ≈0.0144..0.0168.
        let wb = m.mix(500.0, 1000.0).unwrap();
        assert!(wb.samples.iter().all(|&s| s > 0.014 && s < 0.017),
            "seg B src range: {}", wb.samples[0]);
        // Gap-free: window straddling the cut mixes both halves.
        let wc = m.mix(400.0, 600.0).unwrap();
        let mid = wc.frames() / 2;
        assert!(wc.samples[..mid * 2].iter().all(|&s| s < 0.009));
        assert!(wc.samples[mid * 2..].iter().all(|&s| s > 0.013));
    }

    #[test]
    fn camera_bed_applies_offset() {
        // offset +1000ms: out 0..100 reads src 1000..1100ms.
        let mut m = AudioMixer::new(
            SAMPLE_RATE,
            vec![PcmSource::new(Box::new(RampDecoder), SAMPLE_RATE)],
            None, None, Some(0), 1000, vec![],
        );
        let w = m.mix(0.0, 100.0).unwrap();
        // src ≈1000..1100ms → frames 48000..52800 → ≈0.0048..0.00528.
        assert!(w.samples.iter().all(|&s| s > 0.004 && s < 0.006),
            "camera offset: {}", w.samples[0]);
    }

    #[test]
    fn loop_safe_identical_windows() {
        let mut m = mixer_with(vec![clip_bed(0, 0.0, 1000.0, 1.0)]);
        let a = m.mix(100.0, 200.0).unwrap();
        let b = m.mix(100.0, 200.0).unwrap();
        assert_eq!(a.samples, b.samples, "same window → identical PCM");
        // Out-of-order pulls also deterministic.
        let c = m.mix(0.0, 100.0).unwrap();
        let d = m.mix(0.0, 100.0).unwrap();
        assert_eq!(c.samples, d.samples);
    }

    #[test]
    fn block_cache_amortizes_decodes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        struct CountingDecoder(Arc<AtomicUsize>);
        impl AudioDecoder for CountingDecoder {
            fn decode_span(&mut self, _src_ms: i64, dur_ms: i64) -> Result<Vec<f32>> {
                self.0.fetch_add(1, Ordering::Relaxed);
                let frames = (dur_ms.max(0) as f64 * SAMPLE_RATE as f64 / 1000.0).round() as usize;
                Ok(vec![0.5; frames * 2])
            }
        }
        let calls = Arc::new(AtomicUsize::new(0));
        let mut m = AudioMixer::new(
            SAMPLE_RATE,
            vec![PcmSource::new(Box::new(CountingDecoder(calls.clone())), SAMPLE_RATE)],
            None, None, None, 0,
            vec![clip_bed(0, 0.0, 2000.0, 1.0)],
        );
        // 20 sequential 100ms windows over 2s = 8 blocks @250ms.
        for w in 0..20 {
            let win = m.mix(w as f64 * 100.0, (w + 1) as f64 * 100.0).unwrap();
            assert!(win.samples.iter().all(|&s| (s - 0.5).abs() < 1e-6));
        }
        let n = calls.load(Ordering::Relaxed);
        assert!(n <= 10, "block cache should amortize: {n} decode calls for 20 windows");
    }

    #[test]
    fn eof_short_decode_zero_pads() {
        // Decoder simulating EOF at src 500ms — spans past it return
        // short/empty reads, the mixer must zero-pad.
        struct ShortDecoder;
        impl AudioDecoder for ShortDecoder {
            fn decode_span(&mut self, src_ms: i64, dur_ms: i64) -> Result<Vec<f32>> {
                if src_ms >= 500 {
                    return Ok(Vec::new());
                }
                let frames = (dur_ms.max(0) as f64 * SAMPLE_RATE as f64 / 1000.0).round() as usize;
                Ok(vec![0.5; frames * 2])
            }
        }
        let mut m = AudioMixer::new(
            SAMPLE_RATE,
            vec![PcmSource::new(Box::new(ShortDecoder), SAMPLE_RATE)],
            None, None, None, 0,
            vec![clip_bed(0, 0.0, 1000.0, 1.0)],
        );
        let w = m.mix(0.0, 1000.0).unwrap();
        // First half has signal, second half silence (zero-pad).
        let mid = w.frames() / 2;
        assert!(w.samples[..mid * 2].iter().any(|&s| s != 0.0));
        assert!(w.samples[mid * 2..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn decode_error_degrades_to_silence_with_warning() {
        struct FailDecoder;
        impl AudioDecoder for FailDecoder {
            fn decode_span(&mut self, _s: i64, _d: i64) -> Result<Vec<f32>> {
                Err(EngineError::Media("boom".into()))
            }
        }
        let mut m = AudioMixer::new(
            SAMPLE_RATE,
            vec![PcmSource::new(Box::new(FailDecoder), SAMPLE_RATE)],
            None, None, None, 0,
            vec![clip_bed(0, 0.0, 1000.0, 1.0)],
        );
        let w = m.mix(0.0, 100.0).unwrap();
        assert!(w.samples.iter().all(|&s| s == 0.0), "failed decode → silence");
        let warns = m.take_warnings();
        assert!(warns.iter().any(|w| w.contains("boom")), "{warns:?}");
        // Dedup: same error doesn't repeat on the next window.
        let _ = m.mix(100.0, 200.0).unwrap();
        assert!(m.take_warnings().is_empty());
    }

    #[test]
    fn fractional_frame_windows_align() {
        // 30fps frame = 33.333ms — sub-ms edges must not drift.
        let mut m = mixer_with(vec![clip_bed(0, 0.0, 1000.0, 1.0)]);
        let mut pos = 0.0;
        for _ in 0..30 {
            let w = m.mix(pos, pos + 1000.0 / 30.0).unwrap();
            assert_eq!(w.frames(), 1600, "33.333ms @48k = 1600 frames");
            pos += 1000.0 / 30.0;
        }
    }
}
