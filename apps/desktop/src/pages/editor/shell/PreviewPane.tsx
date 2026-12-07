import { t } from "@/i18n";
import { useEffect, useState, type ReactNode, type RefObject } from "react";
import { Icon } from "@/parts";
import {
  Camera01Icon,
  PauseIcon,
  PlayIcon,
  SkipBackIcon,
  SkipForwardIcon,
  StepBackIcon,
  StepForwardIcon,
} from "@hugeicons/core-free-icons";
import { formatTimecode } from "../tracks";

/**
 * Concat preview pane chrome (W-073 P1, spec 01-layout §PreviewPane):
 * header (output size/rate) → stage (children) → transport tray
 * (timecode, skip-back/step-back/play/step-forward/skip-forward, save-frame).
 * Transport drives the same videoRef/seekTo path the old UI used.
 */
export function PreviewPane({
  sizeLabel,
  rateLabel,
  clipName,
  children,
  videoRef,
  playheadMs,
  durationMs,
  fps,
  onSeek,
  onSaveFrame,
  savingFrame,
}: {
  sizeLabel: string;
  rateLabel: string;
  clipName?: string;
  children: ReactNode;
  videoRef: RefObject<HTMLVideoElement | null>;
  playheadMs: number;
  durationMs: number;
  fps: number;
  onSeek: (ms: number) => void;
  onSaveFrame: () => void;
  savingFrame?: boolean;
}) {
  const [playing, setPlaying] = useState(false);
  const frameMs = 1000 / Math.max(1, fps);

  // Mirror the <video> element's play state (engine-preview mode has no
  // element — the tray just shows paused and seeks still route via onSeek).
  useEffect(() => {
    const v = videoRef.current;
    if (!v) return;
    const onPlay = () => setPlaying(true);
    const onPause = () => setPlaying(false);
    v.addEventListener("play", onPlay);
    v.addEventListener("pause", onPause);
    setPlaying(!v.paused);
    return () => {
      v.removeEventListener("play", onPlay);
      v.removeEventListener("pause", onPause);
    };
  }, [videoRef]);

  const togglePlay = () => {
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) void v.play().catch(() => undefined);
    else v.pause();
  };

  const step = (dir: 1 | -1) => {
    const v = videoRef.current;
    if (v) v.pause();
    onSeek(Math.max(0, Math.min(durationMs, playheadMs + dir * frameMs)));
  };

  return (
    <section className="cx-pane cx-preview" aria-label={t("Preview")}>
      <div className="cx-preview-head">
        <span className="cx-preview-size">{sizeLabel}</span>
        <span className="cx-preview-rate">{rateLabel}</span>
        {clipName && <span className="cx-preview-clip">{clipName}</span>}
      </div>
      <div className="cx-preview-stage">{children}</div>
      <div className="cx-transport">
        <button type="button" className="cx-iconbtn" onClick={() => onSeek(0)} title={t("Go to start")} aria-label={t("Go to start")}>
          <Icon icon={SkipBackIcon} size={15} />
        </button>
        <button type="button" className="cx-iconbtn" onClick={() => step(-1)} title={t("Step back")} aria-label={t("Step back")}>
          <Icon icon={StepBackIcon} size={15} />
        </button>
        <button
          type="button"
          className="cx-iconbtn cx-transport-play"
          onClick={togglePlay}
          title={playing ? t("Pause") : t("Play")}
          aria-label={playing ? t("Pause") : t("Play")}
        >
          <Icon icon={playing ? PauseIcon : PlayIcon} size={16} />
        </button>
        <button type="button" className="cx-iconbtn" onClick={() => step(1)} title={t("Step forward")} aria-label={t("Step forward")}>
          <Icon icon={StepForwardIcon} size={15} />
        </button>
        <button type="button" className="cx-iconbtn" onClick={() => onSeek(durationMs)} title={t("Go to end")} aria-label={t("Go to end")}>
          <Icon icon={SkipForwardIcon} size={15} />
        </button>
        <span className="cx-transport-time">
          {formatTimecode(playheadMs, fps)} / {formatTimecode(durationMs, fps)}
        </span>
        <span className="cx-transport-spacer" />
        <button
          type="button"
          className="cx-iconbtn"
          onClick={onSaveFrame}
          disabled={savingFrame}
          title={t("Save the current frame as a PNG")}
          aria-label={t("Export frame")}
        >
          <Icon icon={Camera01Icon} size={15} />
        </button>
      </div>
    </section>
  );
}
