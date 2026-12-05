import { useEffect, useRef, useState } from "react";
import { Camera01Icon, PauseIcon, PencilEdit01Icon, PlayIcon, StopIcon, VideoReplayIcon } from "@hugeicons/core-free-icons";
import { t } from "@/i18n";
import { Icon } from "@/parts";
import { clock } from "@/lib/format";
import { invoke } from "@/lib/bridge";

type PreviewFrame = { width: number; height: number; timestampMs: number; bgra: string };

// Cap the preview canvas width — the live frame is full-resolution, but painting
// 1080p every 250 ms is wasteful; 320px reads fine in the small stage.
const PREVIEW_W = 320;

/// Live recording state: a header line (red dot + timer + format), a preview stage with an
/// optional camera PiP, the floating control bar, and a hint. The stage shows the real
/// captured frame (polled from `recorder_preview_frame`) when available, else a placeholder.
export function RecordingView({
  startedAt,
  width,
  height,
  fps,
  audio,
  faceCam,
  paused,
  replayAvailable,
  onPause,
  onAnnotate,
  onSaveReplay,
  onStop,
}: {
  startedAt?: number;
  width: number;
  height: number;
  fps: number;
  audio: boolean;
  faceCam: boolean;
  paused: boolean;
  /** W-070.19b: the rolling replay buffer can be saved without stopping. */
  replayAvailable: boolean;
  onPause: () => void;
  onAnnotate: () => void;
  onSaveReplay: (includeAudio: boolean) => void;
  onStop: () => void;
}) {
  const [now, setNow] = useState(() => Date.now());
  const videoRef = useRef<HTMLVideoElement>(null);
  const streamRef = useRef<MediaStream | null>(null);
  const [cameraAvailable, setCameraAvailable] = useState(false);
  const [cameraError, setCameraError] = useState(false);
  // W-070.19b: include-audio choice for the replay save (default on — the user
  // is recording audio anyway). Reset on remount since it's per-save.
  const [replayAudio, setReplayAudio] = useState(audio);

  // Live captured frame from the native recorder. `hasFrame` gates the canvas
  // over the placeholder; a null/errored frame keeps the placeholder.
  const canvasRef = useRef<HTMLCanvasElement>(null);
  // Reused across frames so we don't allocate buffers every 250 ms.
  const scratch = useRef<{
    bytes: Uint8Array | null;
    img: ImageData | null;
    off: HTMLCanvasElement | null;
  }>({ bytes: null, img: null, off: null });
  const [hasFrame, setHasFrame] = useState(false);
  const hasFrameRef = useRef(false);
  const pausedRef = useRef(paused);
  pausedRef.current = paused;

  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);

  // Poll the preview frame ~4×/s while recording (skip when paused). Stop on
  // unmount. Each frame: base64 → BGRA bytes → RGBA ImageData → paint the canvas.
  useEffect(() => {
    let live = true;
    let timer = 0;

    const paint = (f: PreviewFrame) => {
      const canvas = canvasRef.current;
      if (!canvas || f.width <= 0 || f.height <= 0) return;
      const w = Math.min(PREVIEW_W, f.width);
      const h = Math.round((w / f.width) * f.height);
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      const ctx = canvas.getContext("2d", { alpha: false });
      if (!ctx) return;

      const bin = atob(f.bgra);
      const need = f.width * f.height * 4;
      if (bin.length < need) return;

      const s = scratch.current;
      if (!s.bytes || s.bytes.length !== need) s.bytes = new Uint8Array(need);
      const bytes = s.bytes;
      for (let i = 0; i < need; i++) bytes[i] = bin.charCodeAt(i);

      if (!s.img || s.img.width !== f.width || s.img.height !== f.height) {
        s.img = new ImageData(f.width, f.height);
      }
      const dst = s.img.data;
      // BGRA → RGBA per pixel (swap R/B, force opaque).
      for (let i = 0; i < need; i += 4) {
        dst[i] = bytes[i + 2];
        dst[i + 1] = bytes[i + 1];
        dst[i + 2] = bytes[i];
        dst[i + 3] = 255;
      }

      // putImageData can't scale, so blit full-res onto a cached offscreen
      // canvas and drawImage-scale it to the small visible canvas.
      if (!s.off) s.off = document.createElement("canvas");
      const oc = s.off;
      if (oc.width !== f.width || oc.height !== f.height) {
        oc.width = f.width;
        oc.height = f.height;
      }
      const octx = oc.getContext("2d", { alpha: false });
      if (!octx) return;
      octx.putImageData(s.img, 0, 0);
      ctx.drawImage(oc, 0, 0, w, h);

      if (!hasFrameRef.current) {
        hasFrameRef.current = true;
        setHasFrame(true);
      }
    };

    const tick = async () => {
      if (!live) return;
      if (!pausedRef.current) {
        try {
          const f = await invoke<PreviewFrame | null>("recorder_preview_frame");
          if (live && f && f.bgra) paint(f);
        } catch {
          // Keep the placeholder on any error.
        }
      }
      if (live) timer = window.setTimeout(tick, 250);
    };
    tick();

    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, []);

  // Arm/disarm the camera stream (getUserMedia). Runs once on mount/unmount and
  // whenever faceCam flips. Cleanup on disarm resets error state so the next
  // recording arm starts clean (MED: cameraError not reset on re-arm).
  useEffect(() => {
    if (!faceCam) return;
    let mounted = true;
    navigator.mediaDevices
      .getUserMedia({ video: true, audio: false })
      .then((stream) => {
        if (!mounted) {
          stream.getTracks().forEach((track) => track.stop());
          return;
        }
        streamRef.current = stream;
        setCameraAvailable(true);
        setCameraError(false);
        // Re-assign srcObject after the video element mounts (see the effect below).
      })
      .catch(() => {
        if (!mounted) return;
        setCameraAvailable(false);
        setCameraError(true);
      });
    return () => {
      mounted = false;
      streamRef.current?.getTracks().forEach((track) => track.stop());
      streamRef.current = null;
      setCameraAvailable(false);
      setCameraError(false);
    };
  }, [faceCam]);

  // Wire the stream into the <video> element once it mounts. Guard against
  // assigning srcObject before the DOM node exists — that was leaving PiP black.
  useEffect(() => {
    const el = videoRef.current;
    if (!el || !cameraAvailable || !streamRef.current) return;
    el.srcObject = streamRef.current;
    el.play().catch(() => undefined);
    return () => {
      el.srcObject = null;
    };
  }, [cameraAvailable]);

  const elapsed = startedAt ? Math.max(0, (now - startedAt) / 1000) : 0;
  const label = clock(elapsed);

  return (
    <div className="cp-rec-live">
      <div className="cp-rec-statusline">
        <span className="left">
          <span className="cp-rec-dot" />
          <b className="timer num">{label}</b>
          <span className="cp-gen-meta">
            · {width}×{height} · {fps} fps
          </span>
        </span>
        <span className="cp-gen-meta">
          {audio ? t("Microphone on") : t("Microphone off")} · {faceCam ? (cameraError ? t("Camera unavailable") : t("Camera on")) : t("Camera off")}
        </span>
      </div>

      <div className="cp-rec-preview">
        <div className="scene" data-label={paused ? t("Paused") : t("Live preview")} />
        <canvas
          ref={canvasRef}
          className="cp-rec-live-canvas"
          data-on={hasFrame || undefined}
          aria-label={t("Live preview")}
          width={PREVIEW_W}
          height={Math.round((PREVIEW_W * 9) / 16)}
        />
        {faceCam && cameraAvailable && (
          <div className="cp-rec-pip">
            <video ref={videoRef} autoPlay muted playsInline style={{ width: "100%", height: "100%", objectFit: "cover", borderRadius: "inherit" }} />
            <span className="cp-rec-pip-label">
              <Icon icon={Camera01Icon} size={14} stroke={1.6} /> {t("Camera preview")}
            </span>
          </div>
        )}
        {faceCam && !cameraAvailable && !cameraError && (
          <div className="cp-rec-pip">
            <Icon icon={Camera01Icon} size={14} stroke={1.6} /> {t("Starting camera…")}
          </div>
        )}
        {faceCam && cameraError && (
          <div className="cp-rec-pip cp-rec-pip-error">
            <Icon icon={Camera01Icon} size={14} stroke={1.6} /> {t("Camera unavailable")}
          </div>
        )}
      </div>

      <div className="cp-rec-cbar">
        <span className="timer">
          <span className="cp-rec-dot" />
          <span className="num">{label}</span>
        </span>
        <span className="sep" />
        <button type="button" className="cp-rec-ctl" onClick={onPause} aria-label={paused ? t("Resume") : t("Pause")}>
          <Icon icon={paused ? PlayIcon : PauseIcon} size={16} /> {paused ? t("Resume") : t("Pause")}
        </button>
        <button type="button" className="cp-rec-ctl" onClick={onAnnotate}>
          <Icon icon={PencilEdit01Icon} size={16} /> {t("Annotate")}
        </button>
        {replayAvailable && (
          <span className="cp-rec-replay">
            <button
              type="button"
              className="cp-rec-ctl"
              onClick={() => onSaveReplay(replayAudio)}
              aria-label={t("Save replay")}
            >
              <Icon icon={VideoReplayIcon} size={16} /> {t("Save replay")}
            </button>
            <label className="cp-rec-replay-audio">
              <input type="checkbox" checked={replayAudio} onChange={(e) => setReplayAudio(e.target.checked)} />
              {t("With audio")}
            </label>
          </span>
        )}
        <button type="button" className="cp-rec-ctl dark" onClick={onStop} aria-label={t("Stop")}>
          <Icon icon={StopIcon} size={16} /> {t("Stop")}
        </button>
      </div>

      <div className="cp-rec-hint">{t("The floating bar stays above other windows while you record · Ctrl/Cmd+Shift+R stops")}</div>
    </div>
  );
}