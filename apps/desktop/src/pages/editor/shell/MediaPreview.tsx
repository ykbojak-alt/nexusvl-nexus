import { useEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { Icon } from "@/parts";
import { Dialog } from "@/components/ui/dialog";
import { fileSrc } from "@/lib/bridge";
import { PauseIcon, PlayIcon, VolumeHighIcon, VolumeOffIcon } from "@hugeicons/core-free-icons";
import type { Asset } from "@/pages/library/model";

// W-073: double-click a media-bin card to watch it in a built-in player
// (never the system player). Video/audio get a minimal transport — play/pause,
// seek, volume/mute — images just show. Route-less so it stays over the editor.

function clockShort(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) sec = 0;
  const m = Math.floor(sec / 60);
  const s = Math.floor(sec % 60);
  return `${m}:${String(s).padStart(2, "0")}`;
}

function kindFor(asset: Asset): "video" | "audio" | "image" {
  return asset.type === "audio" || asset.type === "image" ? asset.type : "video";
}

export function MediaPreview({ asset, onClose }: { asset: Asset | null; onClose: () => void }) {
  const mediaRef = useRef<HTMLVideoElement | HTMLAudioElement | null>(null);
  const [playing, setPlaying] = useState(false);
  const [current, setCurrent] = useState(0);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(1);
  const [muted, setMuted] = useState(false);
  const [failed, setFailed] = useState(false);

  const kind = asset ? kindFor(asset) : "video";
  const isImage = kind === "image";
  const src = asset ? fileSrc(asset.path) : "";

  // Reset transport whenever a different asset is opened.
  useEffect(() => {
    setPlaying(false);
    setCurrent(0);
    setFailed(false);
    setDuration(asset && asset.durS ? asset.durS : 0);
  }, [asset?.id, asset?.durS]);

  // Mirror the media element state into React (works for both <video>/<audio>).
  useEffect(() => {
    const m = mediaRef.current;
    if (!m) return;
    m.volume = muted ? 0 : volume;
  }, [volume, muted, asset?.id]);

  const onTime = () => {
    const m = mediaRef.current;
    if (m) setCurrent(m.currentTime || 0);
  };
  const onMeta = () => {
    const m = mediaRef.current;
    if (m && Number.isFinite(m.duration)) setDuration(m.duration || 0);
  };

  const togglePlay = () => {
    const m = mediaRef.current;
    if (!m) return;
    if (m.paused) void m.play().catch(() => setFailed(true));
    else m.pause();
  };

  const seekTo = (sec: number) => {
    const m = mediaRef.current;
    if (m) m.currentTime = sec;
    setCurrent(sec);
  };

  const transport = !isImage && (
    <div className="cp-mediapreview-transport">
      <button
        type="button"
        className="cp-mediapreview-play"
        aria-label={playing ? t("Pause") : t("Play")}
        title={playing ? t("Pause") : t("Play")}
        onClick={togglePlay}
      >
        <Icon icon={playing ? PauseIcon : PlayIcon} size={18} />
      </button>
      <span className="cp-mediapreview-time">{clockShort(current)}</span>
      <input
        type="range"
        className="cp-mediapreview-seek"
        aria-label={t("Seek")}
        min={0}
        max={Math.max(duration, 0.01)}
        step={0.01}
        value={Math.min(current, duration || 0)}
        onChange={(e) => seekTo(Number(e.target.value))}
      />
      <span className="cp-mediapreview-time">{clockShort(duration)}</span>
      <button
        type="button"
        className="cp-mediapreview-mute"
        aria-label={t("Mute")}
        aria-pressed={muted}
        title={t("Mute")}
        onClick={() => setMuted((v) => !v)}
      >
        <Icon icon={muted ? VolumeOffIcon : VolumeHighIcon} size={18} />
      </button>
      <input
        type="range"
        className="cp-mediapreview-vol"
        aria-label={t("Volume")}
        min={0}
        max={1}
        step={0.01}
        value={muted ? 0 : volume}
        onChange={(e) => {
          const v = Number(e.target.value);
          setVolume(v);
          if (v > 0 && muted) setMuted(false);
        }}
      />
    </div>
  );

  return (
    <Dialog
      open={!!asset}
      onOpenChange={(v) => {
        if (!v) onClose();
      }}
      title={t("Preview")}
      description={asset ? asset.title || asset.path : undefined}
      closeLabel={t("Close")}
      size="lg"
      width={720}
    >
      <div className="cp-mediapreview">
        {failed ? (
          <div className="cp-mediapreview-fail">{t("Couldn't play this video")}</div>
        ) : isImage ? (
          <img className="cp-mediapreview-img" src={src} alt={asset?.title || ""} />
        ) : kind === "audio" ? (
          <>
            <div className="cp-mediapreview-audio">
              <Icon icon={VolumeHighIcon} size={48} />
            </div>
            <audio
              ref={mediaRef as React.RefObject<HTMLAudioElement>}
              src={src}
              onTimeUpdate={onTime}
              onLoadedMetadata={onMeta}
              onPlay={() => setPlaying(true)}
              onPause={() => setPlaying(false)}
              onError={() => setFailed(true)}
            />
          </>
        ) : (
          <video
            ref={mediaRef as React.RefObject<HTMLVideoElement>}
            className="cp-mediapreview-video"
            src={src}
            playsInline
            onTimeUpdate={onTime}
            onLoadedMetadata={onMeta}
            onPlay={() => setPlaying(true)}
            onPause={() => setPlaying(false)}
            onClick={togglePlay}
            onDoubleClick={togglePlay}
            onError={() => setFailed(true)}
          />
        )}
        {transport}
      </div>
    </Dialog>
  );
}
