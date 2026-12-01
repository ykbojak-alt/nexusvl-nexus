import { useEffect, useRef, useState } from "react";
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
  const videoRef = useRef<HTMLVideoElement>(null);
  const streamRef = useRef<MediaStream | null>(null);
  const [cameraAvailable, setCameraAvailable] = useState(false);
  const [cameraError, setCameraError] = useState(false);

  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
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
        <button type="button" className="cp-rec-ctl dark" onClick={onStop} aria-label={t("Stop")}>
          <Icon icon={StopIcon} size={16} /> {t("Stop")}
        </button>
      </div>

      <div className="cp-rec-hint">{t("The floating bar stays above other windows while you record · Ctrl/Cmd+Shift+R stops")}</div>
    </div>
  );
}