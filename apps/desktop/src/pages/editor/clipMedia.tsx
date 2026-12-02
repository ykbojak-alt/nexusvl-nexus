import { useEffect, useRef, useState } from "react";
import { invoke } from "@/lib/bridge";
import type { TrackClip } from "./tracks";

// ---------------------------------------------------------------------------
// Waveform + filmstrip backgrounds for timeline clips (E5).
//
// These are pure presentation: small payloads fetched on demand and cached at
// module scope so scrolling/redraws never re-hit the backend. Everything is
// cancel-safe — a component unmounting mid-fetch just discards the result.
// ---------------------------------------------------------------------------

type PeaksResponse = { peaks: { peaks: number[]; blockMs: number } | number[] | null; cached?: boolean };

// True when a backend error means the media file is gone (vs. "no audio stream").
function isMissingError(e: unknown): boolean {
  return /media file missing|not found|no such file/i.test(String(e));
}

const peaksCache = new Map<string, number[] | null>();
const peaksInflight = new Map<string, Promise<number[] | null>>();

function extractPeaks(resp: PeaksResponse | null): number[] | null {
  if (!resp) return null;
  const p = (resp as { peaks?: unknown }).peaks;
  if (!p) return null;
  if (Array.isArray(p)) return p as number[];
  const inner = (p as { peaks?: unknown }).peaks;
  return Array.isArray(inner) ? (inner as number[]) : null;
}

/** Fetch (and cache) waveform peaks for one project media file. */
function loadPeaks(projectId: string, file: string, onMissing?: () => void): Promise<number[] | null> {
  const key = `${projectId}\u0000${file}`;
  if (peaksCache.has(key)) return Promise.resolve(peaksCache.get(key) ?? null);
  const existing = peaksInflight.get(key);
  if (existing) return existing;
  const job = invoke<PeaksResponse>("recorder_project_waveform", { projectId, file })
    .then((resp) => {
      const peaks = extractPeaks(resp);
      peaksCache.set(key, peaks);
      return peaks;
    })
    .catch((e) => {
      if (isMissingError(e)) onMissing?.();
      peaksCache.set(key, null);
      return null;
    })
    .finally(() => peaksInflight.delete(key));
  peaksInflight.set(key, job);
  return job;
}

/**
 * Audio waveform drawn under a clip. Resamples the file's peaks into the clip's
 * own `[srcInMs, srcOutMs]` window so the drawn shape matches the trimmed clip.
 */
export function Waveform({
  projectId,
  clip,
  onMissing,
}: {
  projectId: string;
  clip: TrackClip;
  onMissing?: () => void;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [peaks, setPeaks] = useState<number[] | null | undefined>(undefined);

  useEffect(() => {
    let dead = false;
    void loadPeaks(projectId, clip.source.file, onMissing).then((p) => {
      if (!dead) setPeaks(p);
    });
    return () => {
      dead = true;
    };
    // onMissing is stable from the parent (useCallback); file drives reloads.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectId, clip.source.file]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !peaks) return;
    const draw = () => {
      const rect = canvas.getBoundingClientRect();
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      const w = Math.max(1, Math.round(rect.width * dpr));
      const h = Math.max(1, Math.round(rect.height * dpr));
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.clearRect(0, 0, w, h);
      ctx.fillStyle = "rgba(255,255,255,0.42)";
      const mid = h / 2;
      const n = peaks.length;
      if (n === 0) return;
      // Map the clip's source range onto the peaks array (block-based).
      const total = Math.max(1, clip.srcOutMs);
      const from = Math.max(0, Math.min(n - 1, Math.floor((clip.srcInMs / total) * n)));
      const to = Math.max(from + 1, Math.min(n, Math.ceil((clip.srcOutMs / total) * n)));
      const span = to - from;
      const cols = Math.max(1, Math.floor(w / dpr));
      for (let x = 0; x < cols; x++) {
        const idx = from + Math.floor((x / cols) * span);
        const amp = Math.max(0, Math.min(1, peaks[idx] ?? 0));
        const bar = Math.max(dpr, amp * h * 0.92);
        ctx.fillRect(x * dpr, mid - bar / 2, dpr, bar);
      }
    };
    draw();
    const ro = new ResizeObserver(draw);
    ro.observe(canvas);
    return () => ro.disconnect();
  }, [peaks, clip.srcInMs, clip.srcOutMs]);

  if (peaks === null) return null; // no audio stream / error → nothing
  return <canvas ref={canvasRef} className="cp-editor-tracks-clip-wave" aria-hidden="true" />;
}

type FilmstripResponse = { items: { file: string; thumbs?: string[]; error?: string }[] };
const stripCache = new Map<string, string[] | null>();
const stripInflight = new Map<string, Promise<string[] | null>>();

function stripKey(clip: TrackClip): string {
  return `${clip.source.file}\u0000${clip.srcInMs}\u0000${clip.srcOutMs}`;
}

/**
 * Filmstrip thumbnails (base64 JPEG) painted across a video/image clip as its
 * background. Fetches ≤8 evenly spaced frames per clip, cached by src range.
 */
export function Filmstrip({
  projectId,
  clip,
  onMissing,
}: {
  projectId: string;
  clip: TrackClip;
  onMissing?: () => void;
}) {
  const [thumbs, setThumbs] = useState<string[] | null | undefined>(undefined);

  useEffect(() => {
    const key = stripKey(clip);
    let dead = false;
    const cached = stripCache.get(key);
    if (cached !== undefined) {
      setThumbs(cached);
      return;
    }
    const existing = stripInflight.get(key);
    const job =
      existing ??
      invoke<FilmstripResponse>("recorder_project_filmstrip", {
        projectId,
        items: [{ file: clip.source.file, srcInMs: clip.srcInMs, srcOutMs: clip.srcOutMs, count: 8 }],
      })
        .then((resp) => {
          const entry = resp?.items?.[0];
          // Per-item error (e.g. "media file missing: …") marks the clip missing.
          if (entry?.error && isMissingError(entry.error)) onMissing?.();
          const t = entry?.thumbs?.length ? entry.thumbs : null;
          stripCache.set(key, t);
          return t;
        })
        .catch((e) => {
          if (isMissingError(e)) onMissing?.();
          stripCache.set(key, null);
          return null;
        })
        .finally(() => stripInflight.delete(key));
    if (!existing) stripInflight.set(key, job);
    void job.then((t) => {
      if (!dead) setThumbs(t);
    });
    return () => {
      dead = true;
    };
  }, [projectId, clip]);

  if (!thumbs || thumbs.length === 0) return null;
  return (
    <div className="cp-editor-tracks-clip-strip" aria-hidden="true">
      {thumbs.map((b64, i) => (
        <span
          key={i}
          className="cp-editor-tracks-clip-strip-thumb"
          style={{ backgroundImage: `url(data:image/jpeg;base64,${b64})` }}
        />
      ))}
    </div>
  );
}
