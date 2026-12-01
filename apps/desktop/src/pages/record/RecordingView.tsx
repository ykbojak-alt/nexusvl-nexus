import { useEffect, useState } from "react";
import { Camera01Icon, PauseIcon, PencilEdit01Icon, PlayIcon, StopIcon } from "@hugeicons/core-free-icons";
import { t } from "@/i18n";
import { Icon } from "@/parts";
import { clock } from "@/lib/format";

/// Live recording state: a header line (red dot + timer + format), a preview stage with an
/// optional camera PiP, the floating control bar, and a hint. Pause is a no-op toggle in the
/// mock (the sidecar has no pause); Stop ends the recording and imports it.
export function RecordingView({
  startedAt,
  width,
  height,
  fps,
  audio,
  faceCam,
  paused,
  onPause,
  onAnnotate,
  onStop,
}: {
  startedAt?: number;
  width: number;
  height: number;
  fps: number;
  audio: boolean;
  faceCam: boolean;
  paused: boolean;
  onPause: () => void;
  onAnnotate: () => void;
  onStop: () => void;
}) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);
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
          {audio ? t("Microphone on") : t("Microphone off")} · {faceCam ? t("Camera on") : t("Camera off")}
        </span>
      </div>

      <div className="cp-rec-preview">
        <div className="scene" data-label={paused ? t("Paused") : t("Live preview")} />
        {faceCam && (
          <div className="cp-rec-pip">
            <Icon icon={Camera01Icon} size={14} stroke={1.6} /> {t("Camera preview")}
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
        <button type="button" className="cp-rec-ctl dark" onClick={onStop} aria-label={t("Stop")}>
          <Icon icon={StopIcon} size={16} /> {t("Stop")}
        </button>
      </div>

      <div className="cp-rec-hint">{t("The floating bar stays above other windows while you record · Ctrl/Cmd+Shift+R stops")}</div>
    </div>
  );
}
