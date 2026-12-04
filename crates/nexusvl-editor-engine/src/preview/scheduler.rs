//! [`DecodeScheduler`] — preview decode ordering + stale-job cancellation
//! (E4 §6.E, accept §5).
//!
//! Contract: the session submits output-timeline requests; the scheduler
//! maps `out_ms → src_ms` through the shared [`TimelineResolver`]
//! (HIGH-2 — same `SegmentResolver` export uses), prioritizes the
//! playhead-nearest pending request, and decodes via an injected
//! [`FrameDecoder`]. Generation tokens make stale jobs lose: a seek/scrub
//! bumps the clock generation and [`cancel_older_than`] drops everything
//! below it — "last target wins" (accept §4/§9).
//!
//! Decode itself is synchronous inside [`poll`] — one frame per call.
//! This keeps the engine deterministic and testable; a threaded
//! decode-ahead pool is a desktop-integration follow-up (noted in the
//! E4 report as a known limitation, not a parity issue: cached frames
//! are identical regardless of who decoded them).

use crate::compositor::{FrameInput, TimelineResolver};
use crate::error::{EngineError, Result};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// One decoded source frame before scene compositing.
#[derive(Debug, Clone)]
pub struct DecodedRaw {
    /// Tightly packed RGBA8 at native source size.
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Source-media timestamp, ms.
    pub pts_ms: i64,
}

/// Decode one source frame at `src_ms`. Implementations: ffmpeg
/// (`FfmpegDecoder`), test mocks. `Send` so sessions can live in the
/// desktop's managed command state.
pub trait FrameDecoder: Send {
    fn decode(&mut self, src_ms: i64) -> Result<DecodedRaw>;
}

/// Boxed decoders are themselves decoders (session stores trait objects).
impl FrameDecoder for Box<dyn FrameDecoder> {
    fn decode(&mut self, src_ms: i64) -> Result<DecodedRaw> {
        (**self).decode(src_ms)
    }
}

/// Scheduler-facing decoded frame on the OUTPUT timeline.
#[derive(Debug, Clone)]
pub struct DecodedFrame {
    pub out_ms: i64,
    pub generation: u64,
    pub input: FrameInput,
}

/// Handle returned by [`DecodeScheduler::request`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeTicket {
    pub seq: u64,
    pub generation: u64,
}

/// Decode scheduling contract (accept §5).
pub trait DecodeScheduler {
    /// Queue a decode for output time `out_ms` under `generation`.
    fn request(&mut self, out_ms: i64, generation: u64) -> DecodeTicket;
    /// Decode and return the highest-priority pending frame whose
    /// generation is still current; `None` when the queue is empty or
    /// every pending job is stale.
    fn poll(&mut self) -> Result<Option<DecodedFrame>>;
    /// Drop all pending jobs with `generation < keep_from` (stale seeks).
    fn cancel_older_than(&mut self, keep_from: u64);
    /// Pending job count (diagnostics).
    fn pending(&self) -> usize;
}

/// Priority queue scheduler: nearest-to-playhead first, FIFO inside a
/// generation. Stale-generation entries are skipped lazily on poll and
/// eagerly on `cancel_older_than`.
pub struct PriorityDecodeScheduler<R, D>
where
    R: TimelineResolver,
    D: FrameDecoder,
{
    resolver: R,
    decoder: D,
    /// Min-heap on (priority_distance, seq). `priority` = |out_ms -
    /// playhead_ms| supplied per request via the session.
    heap: BinaryHeap<Reverse<(i64, u64)>>,
    jobs: std::collections::HashMap<u64, (i64, u64)>, // seq -> (out_ms, generation)
    next_seq: u64,
    playhead_ms: i64,
}

impl<R, D> PriorityDecodeScheduler<R, D>
where
    R: TimelineResolver,
    D: FrameDecoder,
{
    pub fn new(resolver: R, decoder: D) -> Self {
        PriorityDecodeScheduler {
            resolver,
            decoder,
            heap: BinaryHeap::new(),
            jobs: std::collections::HashMap::new(),
            next_seq: 0,
            playhead_ms: 0,
        }
    }

    /// Update the playhead used for priority distance.
    pub fn set_playhead(&mut self, out_ms: i64) {
        self.playhead_ms = out_ms;
    }
}

impl<R, D> DecodeScheduler for PriorityDecodeScheduler<R, D>
where
    R: TimelineResolver + Clone,
    D: FrameDecoder,
{
    fn request(&mut self, out_ms: i64, generation: u64) -> DecodeTicket {
        let seq = self.next_seq;
        self.next_seq += 1;
        let dist = (out_ms - self.playhead_ms).abs();
        self.heap.push(Reverse((dist, seq)));
        self.jobs.insert(seq, (out_ms, generation));
        DecodeTicket { seq, generation }
    }

    fn poll(&mut self) -> Result<Option<DecodedFrame>> {
        while let Some(Reverse((_, seq))) = self.heap.pop() {
            let Some((out_ms, generation)) = self.jobs.remove(&seq) else {
                continue; // already cancelled — stale job loses
            };
            let Some(src_ms) = self.resolver.map_out_to_src(out_ms) else {
                // Gap in the timeline: no base frame — return an empty
                // marker so the compositor fills background only.
                return Ok(Some(DecodedFrame {
                    out_ms,
                    generation,
                    input: FrameInput { width: 0, height: 0, rgba: Vec::new(), pts_ms: -1 },
                }));
            };
            let raw = self.decoder.decode(src_ms)?;
            return Ok(Some(DecodedFrame {
                out_ms,
                generation,
                input: FrameInput {
                    width: raw.width,
                    height: raw.height,
                    rgba: raw.rgba,
                    pts_ms: raw.pts_ms,
                },
            }));
        }
        Ok(None)
    }

    fn cancel_older_than(&mut self, keep_from: u64) {
        // Mark stale seqs; heap entries are skipped lazily in poll.
        let dead: Vec<u64> = self
            .jobs
            .iter()
            .filter(|(_, (_, gen))| *gen < keep_from)
            .map(|(seq, _)| *seq)
            .collect();
        for seq in dead {
            self.jobs.remove(&seq);
        }
        // Heap keeps dead entries — they pop to nothing in poll.
    }

    fn pending(&self) -> usize {
        self.jobs.len()
    }
}

/// ffmpeg-backed decoder: one `ffmpeg -ss … -frames:v 1 -f rawvideo
/// -pix_fmt rgba` call per frame at the *source* timestamp. Input seeking
/// (`-ss` before `-i`) is fast but keyframe-accurate only — acceptable
/// for preview (export remains truth); documented in the E4 report.
pub struct FfmpegDecoder {
    ffmpeg: std::path::PathBuf,
    input: std::path::PathBuf,
    width: u32,
    height: u32,
}

impl FfmpegDecoder {
    pub fn new(
        ffmpeg: impl Into<std::path::PathBuf>,
        input: impl Into<std::path::PathBuf>,
        size: (u32, u32),
    ) -> Self {
        FfmpegDecoder {
            ffmpeg: ffmpeg.into(),
            input: input.into(),
            width: size.0,
            height: size.1,
        }
    }
}

impl FrameDecoder for FfmpegDecoder {
    fn decode(&mut self, src_ms: i64) -> Result<DecodedRaw> {
        let secs = src_ms.max(0) as f64 / 1000.0;
        let want = self.width as usize * self.height as usize * 4;
        let mut cmd = std::process::Command::new(&self.ffmpeg);
        cmd.args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-ss", &format!("{secs:.3}"),
            "-i", &self.input.display().to_string(),
            "-frames:v", "1",
            "-f", "rawvideo", "-pix_fmt", "rgba",
            "pipe:1",
        ]);
        crate::no_window(&mut cmd);
        let out = cmd
            .output()
            .map_err(|e| EngineError::Media(format!("ffmpeg spawn: {e}")))?;
        if !out.status.success() {
            return Err(EngineError::Media(format!(
                "frame decode failed at {src_ms}ms: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        if out.stdout.len() < want {
            return Err(EngineError::Media(format!(
                "short decode: got {} bytes, want {want}",
                out.stdout.len()
            )));
        }
        Ok(DecodedRaw {
            rgba: out.stdout[..want].to_vec(),
            width: self.width,
            height: self.height,
            pts_ms: src_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::SegmentPlan;
    use crate::SegmentResolver;

    struct MockDecoder {
        calls: Vec<i64>,
    }
    impl FrameDecoder for MockDecoder {
        fn decode(&mut self, src_ms: i64) -> Result<DecodedRaw> {
            self.calls.push(src_ms);
            Ok(DecodedRaw { rgba: vec![src_ms as u8; 16], width: 2, height: 2, pts_ms: src_ms })
        }
    }

    fn resolver() -> SegmentResolver {
        SegmentResolver::new(vec![SegmentPlan {
            id: "s".into(),
            src_start_ms: 0,
            src_end_ms: 10_000,
            out_start_ms: 0,
            out_end_ms: 10_000,
        }])
    }

    #[test]
    fn poll_decodes_nearest_to_playhead_first() {
        let mut s = PriorityDecodeScheduler::new(resolver(), MockDecoder { calls: Vec::new() });
        s.set_playhead(1000);
        s.request(5000, 1);
        s.request(900, 1);
        s.request(1200, 1);
        // Decoder is private — check via poll order through a wrapper.
        // PriorityDecodeScheduler owns decoder; expose decoded pts via poll.
        // Distances to playhead 1000: 900→100, 1200→200, 5000→4000.
        let f1 = s.poll().unwrap().unwrap();
        assert_eq!(f1.out_ms, 900, "nearest to playhead 1000 wins");
        let f2 = s.poll().unwrap().unwrap();
        assert_eq!(f2.out_ms, 1200);
        let f3 = s.poll().unwrap().unwrap();
        assert_eq!(f3.out_ms, 5000);
        assert!(s.poll().unwrap().is_none());
    }

    #[test]
    fn cancel_drops_stale_generation() {
        let mut s = PriorityDecodeScheduler::new(resolver(), MockDecoder { calls: Vec::new() });
        s.request(100, 1);
        s.request(200, 1);
        s.request(300, 2); // new generation
        s.cancel_older_than(2);
        assert_eq!(s.pending(), 1);
        let f = s.poll().unwrap().unwrap();
        assert_eq!(f.generation, 2);
        assert!(s.poll().unwrap().is_none());
    }

    #[test]
    fn gap_maps_to_empty_frame() {
        // Resolver with a gap: out 0..1000 → src 0..1000, out 1000..2000 → src 2000..3000.
        let r = SegmentResolver::new(vec![
            SegmentPlan { id: "a".into(), src_start_ms: 0, src_end_ms: 1_000, out_start_ms: 0, out_end_ms: 1_000 },
            SegmentPlan { id: "b".into(), src_start_ms: 2_000, src_end_ms: 3_000, out_start_ms: 1_000, out_end_ms: 2_000 },
        ]);
        let mut s = PriorityDecodeScheduler::new(r, MockDecoder { calls: Vec::new() });
        s.request(500, 1);   // maps to src 500
        s.request(1500, 1);  // out 1500 → src 2500 (inside plan b)
        // out_ms 1050 in plan b too. For a true gap we'd need disabled gap —
        // map_out_to_src returns None only outside all plans; here coverage
        // is contiguous in OUT space. Test the None path via out-of-range:
        s.request(99_999, 1);
        let mut got = Vec::new();
        while let Some(f) = s.poll().unwrap() {
            got.push((f.out_ms, f.input.width));
        }
        assert!(got.iter().any(|(o, w)| *o == 500 && *w == 2));
        assert!(got.iter().any(|(o, w)| *o == 99_999 && *w == 0), "gap → empty frame");
    }

    #[test]
    fn ffmpeg_decoder_errors_without_tools() {
        // Smoke: constructing the ffmpeg decoder with a bogus path errors
        // on decode, not on construction.
        let mut d = crate::preview::scheduler::FfmpegDecoder::new(
            std::path::PathBuf::from("/nonexistent/ffmpeg"),
            std::path::PathBuf::from("/nonexistent/in.mp4"),
            (640, 360),
        );
        assert!(d.decode(0).is_err());
    }
}
