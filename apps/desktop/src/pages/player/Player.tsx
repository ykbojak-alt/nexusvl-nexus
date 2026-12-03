import { useCallback, useEffect, useRef, useState } from "react";
import { Icon } from "@/parts";
import { PlayIcon, PauseIcon, SkipBackIcon, SkipForwardIcon, Volume02Icon, VolumeMute02Icon, ExpandIcon, CollapseIcon, SettingsIcon, DeleteIcon, SparklesIcon, ChevronLeftIcon, ChevronRightIcon, VolumeLowIcon, VolumeHighIcon, ImageIcon, RepeatIcon, ScissorIcon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { Select, type SelectOption } from "@/components/ui/select";
import { DropdownMenu } from "@/components/ui/dropdown-menu";
import { t } from "@/i18n";
import { clock } from "@/lib/format";
import { fileSrc, invoke, native, platform } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { go, useRoute } from "@/lib/route";
import { useApp } from "@/lib/store";
import { Topbar } from "@/shell/Topbar";
export function Player() {
  const route = useRoute();
  const assetId = parseInt(route.params.get("asset") ?? "", 10);

  const [asset, setAsset] = useState<Asset | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const videoRef = useRef<HTMLVideoElement>(null);
  // The player root (video + controls): what we put into fullscreen so the
  // custom controls travel with the picture.
  const playerRootRef = useRef<HTMLDivElement>(null);
  const [playing, setPlaying] = useState(false);
  const [muted, setMuted] = useState(false);
  const [volume, setVolume] = useState(1);
  const [playbackRate, setPlaybackRate] = useState(1);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [waveform, setWaveform] = useState<number[]>([]);
  const [seeking, setSeeking] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  // Drag-scrub state: while scrubbing, `scrubMs` is the previewed time and the
  // media is paused; on release we commit. `hoverMs` drives the time tooltip.
  const [scrubMs, setScrubMs] = useState<number | null>(null);
  const [hoverMs, setHoverMs] = useState<number | null>(null);
  const [showTrim, setShowTrim] = useState(false);
  const [trimIn, setTrimIn] = useState(0);
  const [trimOut, setTrimOut] = useState(0);
  const [trimBusy, setTrimBusy] = useState(false);
  const [replacementAudio, setReplacementAudio] = useState<string | null>(null);
  const [silenceData, setSilenceData] = useState<SilenceData | null>(null);
  const [silenceBusy, setSilenceBusy] = useState(false);
  const [silencePad, setSilencePad] = useState(0.4);
  const [keepRanges, setKeepRanges] = useState<{ start: number; end: number }[]>([]);
  const [cutBusy, setCutBusy] = useState(false);
  const [muteAudio, setMuteAudio] = useState(false);
  const [preciseCut, setPreciseCut] = useState(true);
  const [snapshotBusy, setSnapshotBusy] = useState(false);
  const [abLoopActive, setAbLoopActive] = useState(false);
  const [abPointA, setAbPointA] = useState<number | null>(null);
  const [abPointB, setAbPointB] = useState<number | null>(null);

  useEffect(() => {
    if (!assetId) {
      setLoading(false);
      setError(t("No asset selected"));
      return;
    }
    loadAsset();
  }, [assetId]);

  const loadAsset = useCallback(async () => {
    try {
      setLoading(true);
      const a = await invoke<Asset>("library_get", { id: assetId });
      setAsset(a);
      if (a.duration) setDuration(a.duration * 1000);
      try {
        const v = await invoke<SilenceData>("library_silence_scan", { id: assetId, pad: silencePad });
        setSilenceData(v);
        setKeepRanges(v.keep ?? []);
      } catch {
        // silence scan not available yet
      }
      try {
        const peaks = await invoke<number[]>("library_waveform", { id: assetId, n: 200 });
        setWaveform(peaks);
      } catch {
        // waveform not available yet
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [assetId, silencePad]);

  const [mediaSrc, setMediaSrc] = useState("");
  // Same rule as Detail.tsx: media_src only exists on Linux+native; elsewhere
  // the asset protocol serves the file directly.
  const directMedia = platform !== "linux" || !native;
  useEffect(() => {
    if (!asset) return;
    if (directMedia || asset.path.startsWith("http://") || asset.path.startsWith("https://")) {
      setMediaSrc(fileSrc(asset.path));
      return;
    }
    let live = true;
    invoke<string>("media_src", { path: asset.path })
      .then((u) => live && setMediaSrc(u))
      .catch(() => live && setMediaSrc(fileSrc(asset.path)));
    return () => {
      live = false;
    };
  }, [asset, directMedia]);

  const handleTimeUpdate = useCallback(() => {
    if (videoRef.current && !seeking) {
      const t = videoRef.current.currentTime * 1000;
      setCurrentTime(t);
      // AB-loop: when reaching B, seek back to A
      if (abLoopActive && abPointA !== null && abPointB !== null && t >= abPointB) {
        videoRef.current.currentTime = abPointA / 1000;
        setCurrentTime(abPointA);
      }
    }
  }, [seeking, abLoopActive, abPointA, abPointB]);

  // AB-loop precision: timeupdate fires ~4Hz (up to ~250ms late); a rAF loop
  // checks the playhead every frame while the loop is armed and playing.
  useEffect(() => {
    if (!abLoopActive || abPointA === null || abPointB === null || !playing) return;
    let raf = 0;
    const tick = () => {
      const v = videoRef.current;
      if (v && v.currentTime * 1000 >= abPointB) {
        v.currentTime = abPointA / 1000;
        setCurrentTime(abPointA);
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [abLoopActive, abPointA, abPointB, playing]);

  const handleLoadedMetadata = useCallback(() => {
    if (videoRef.current) {
      setDuration(videoRef.current.duration * 1000);
    }
  }, []);

  const handlePlay = useCallback(() => setPlaying(true), []);
  const handlePause = useCallback(() => setPlaying(false), []);

  const handleSeek = useCallback((ms: number) => {
    if (videoRef.current) {
      videoRef.current.currentTime = ms / 1000;
      setCurrentTime(ms);
    }
  }, []);

  // --- Drag-to-scrub seekbar ------------------------------------------------
  // While dragging we preview the target time (and pause the media); on release
  // we commit a single seek. A plain click jumps straight there.
  const scrubWasPlaying = useRef(false);
  const seekbarRef = useRef<HTMLDivElement>(null);
  const msFromClientX = useCallback(
    (clientX: number): number => {
      const el = seekbarRef.current;
      if (!el || duration <= 0) return 0;
      const rect = el.getBoundingClientRect();
      const pct = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
      return Math.round(pct * duration);
    },
    [duration],
  );

  const beginScrub = useCallback(
    (e: React.PointerEvent) => {
      if (duration <= 0) return;
      (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
      scrubWasPlaying.current = playing;
      if (playing) videoRef.current?.pause();
      setSeeking(true);
      const ms = msFromClientX(e.clientX);
      setScrubMs(ms);
      setHoverMs(ms);
    },
    [duration, playing, msFromClientX],
  );

  const moveScrub = useCallback(
    (e: React.PointerEvent) => {
      if (scrubMs === null) return;
      setScrubMs(msFromClientX(e.clientX));
      setHoverMs(msFromClientX(e.clientX));
    },
    [scrubMs, msFromClientX],
  );

  const endScrub = useCallback(
    (e: React.PointerEvent) => {
      if (scrubMs === null) return;
      (e.currentTarget as HTMLElement).releasePointerCapture?.(e.pointerId);
      const ms = msFromClientX(e.clientX);
      handleSeek(ms);
      setScrubMs(null);
      setHoverMs(null);
      setSeeking(false);
      if (scrubWasPlaying.current) void videoRef.current?.play();
      scrubWasPlaying.current = false;
    },
    [scrubMs, msFromClientX, handleSeek],
  );

  // Pointer cancel (system gesture, touch-cancel, drag off-window): abandon the
  // scrub WITHOUT seeking — restore the playhead and, if it was playing, resume.
  // This is the "cancel" path (distinct from release, which commits a seek).
  const cancelScrub = useCallback(() => {
    if (scrubMs === null) return;
    setScrubMs(null);
    setHoverMs(null);
    setSeeking(false);
    if (scrubWasPlaying.current) void videoRef.current?.play();
    scrubWasPlaying.current = false;
  }, [scrubMs]);

  const handleTogglePlay = useCallback(() => {
    if (videoRef.current) {
      if (playing) videoRef.current.pause();
      else videoRef.current.play();
    }
  }, [playing]);

  const handleMuteToggle = useCallback(() => {
    if (videoRef.current) {
      videoRef.current.muted = !muted;
      setMuted(!muted);
    }
  }, [muted]);

  const handleVolumeChange = useCallback((v: number) => {
    if (videoRef.current) {
      videoRef.current.volume = v;
      setVolume(v);
      setMuted(v === 0);
    }
  }, []);

  const handleSpeedChange = useCallback((r: number) => {
    if (videoRef.current) {
      videoRef.current.playbackRate = r;
      setPlaybackRate(r);
    }
  }, []);

  const handleFullscreenToggle = useCallback(() => {
    // Fullscreen is toggled on the player root (so the controls come along),
    // falling back to the <video> element if the root isn't ready.
    const root = playerRootRef.current ?? videoRef.current;
    if (!root) return;
    if (!document.fullscreenElement) {
      root.requestFullscreen?.().catch(() => undefined);
    } else {
      document.exitFullscreen?.().catch(() => undefined);
    }
  }, []);

  // Keep the button/overlay in sync with the *actual* fullscreen state — the
  // user can exit via Esc or the browser chrome, which doesn't go through us.
  useEffect(() => {
    const onChange = () => setFullscreen(Boolean(document.fullscreenElement));
    document.addEventListener("fullscreenchange", onChange);
    return () => document.removeEventListener("fullscreenchange", onChange);
  }, []);

  const handleReplaceAudio = useCallback(async () => {
    if (!asset) return;
    try {
      const picked = await invoke<string | null>("pick_audio_file");
      if (!picked) return;
      notify(t("Picked audio file"), picked);
      // Store picked for trim later
      setReplacementAudio(picked);
    } catch (e) {
      notify(t("Couldn't pick audio"), String(e));
    }
  }, [asset]);

  const handleSaveAudioOnly = useCallback(async () => {
    if (!asset) return;
    try {
      // Use task_convert to convert to m4a (audio only)
      const result = await invoke<{ path: string; assetId: number }>("task_convert", {
        id: assetId,
        format: "m4a",
        height: undefined,
        quality: "high",
      });
      notify(t("Audio saved"), t("Created new asset"));
      go("library", { asset: result.assetId });
    } catch (e) {
      notify(t("Couldn't save audio"), String(e));
    } finally {
      // Do nothing
    }
  }, [asset, assetId]);

  const handleTrimWithReplace = useCallback(async () => {
    if (!asset || trimOut <= trimIn || !replacementAudio) return;
    try {
      setTrimBusy(true);
      const opts = {
        start: trimIn / 1000,
        end: trimOut / 1000,
        mute: muteAudio,
        precise: preciseCut,
        scale_height: undefined,
        bitrate_kbps: undefined,
        replace_audio: replacementAudio,
      };
      const result = await invoke<{ path: string; assetId: number }>("task_trim", { id: assetId, opts });
      notify(t("Replaced audio"), t("Created new asset"));
      setReplacementAudio(null);
      go("library", { asset: result.assetId });
    } catch (e) {
      notify(t("Couldn't replace"), String(e));
    } finally {
      setTrimBusy(false);
    }
  }, [asset, assetId, trimIn, trimOut, muteAudio, preciseCut, replacementAudio]);

  const handleTrim = useCallback(async () => {
    if (!asset || trimOut <= trimIn) return;
    try {
      setTrimBusy(true);
      const opts = {
        start: trimIn / 1000,
        end: trimOut / 1000,
        mute: muteAudio,
        precise: preciseCut,
        scale_height: undefined,
        bitrate_kbps: undefined,
        replace_audio: replacementAudio ?? undefined,
      };
      const result = await invoke<{ path: string; assetId: number }>("task_trim", { id: assetId, opts });
      notify(t("Trim completed"), t("Created new asset"));
      go("library", { asset: result.assetId });
    } catch (e) {
      notify(t("Couldn't trim"), String(e));
    } finally {
      setTrimBusy(false);
    }
  }, [asset, assetId, trimIn, trimOut, muteAudio, preciseCut, replacementAudio]);

  const handleSnapshot = useCallback(async () => {
    if (!asset) return;
    try {
      setSnapshotBusy(true);
      const result = await invoke<{ assetId: number; path: string; timeMs: number }>("library_snapshot", { id: assetId, timeMs: currentTime });
      notify(t("Snapshot saved"), t("Created new asset"));
      go("library", { asset: result.assetId });
    } catch (e) {
      notify(t("Couldn't save snapshot"), String(e));
    } finally {
      setSnapshotBusy(false);
    }
  }, [asset, assetId, currentTime]);

  const [splitBusy, setSplitBusy] = useState(false);
  const handleSplit = useCallback(async () => {
    if (!asset) return;
    try {
      setSplitBusy(true);
      const result = await invoke<{ assetId1: number; assetId2: number }>("task_split", { id: assetId, timeMs: currentTime });
      notify(t("Split completed"), t("Created two new assets"));
      go("library", { asset: result.assetId1 });
    } catch (e) {
      notify(t("Couldn't split"), String(e));
    } finally {
      setSplitBusy(false);
    }
  }, [asset, assetId, currentTime]);

  const handleToggleAbLoop = useCallback(() => {
    setAbLoopActive(!abLoopActive);
    if (abLoopActive) {
      // Turn off: reset A and B
      setAbPointA(null);
      setAbPointB(null);
    } else {
      // Turn on: if no points set yet, default A=0, B=duration
      setAbPointA(0);
      setAbPointB(duration);
    }
  }, [abLoopActive, duration]);

  const handleSetAbPoint = useCallback((point: "A" | "B") => {
    if (!asset) return;
    const ts = currentTime;
    if (point === "A") {
      // Validate A < B if B already set
      if (abPointB !== null && ts >= abPointB) {
        notify(t("Invalid loop point"), t("A must be before B"));
        return;
      }
      setAbPointA(ts);
    } else {
      // Validate B > A
      if (abPointA !== null && ts <= abPointA) {
        notify(t("Invalid loop point"), t("B must be after A"));
        return;
      }
      setAbPointB(ts);
    }
  }, [currentTime, asset, abPointA, abPointB]);

  const handleSilenceScan = useCallback(async () => {
    if (!asset) return;
    try {
      setSilenceBusy(true);
      const v = await invoke<SilenceData>("library_silence_scan", { id: assetId, pad: silencePad });
      setSilenceData(v);
      setKeepRanges(v.keep ?? []);
      notify(t("Silence scan complete"), t("Found {n} keep ranges", { n: (v.keep ?? []).length }));
    } catch (e) {
      notify(t("Couldn't scan"), String(e));
    } finally {
      setSilenceBusy(false);
    }
  }, [asset, assetId, silencePad]);

  const handleCutRanges = useCallback(async () => {
    if (!asset || keepRanges.length === 0) return;
    try {
      setCutBusy(true);
      const result = await invoke<{ path: string; assetId: number }>("task_cut_ranges", { id: assetId, ranges: keepRanges.map((r) => [r.start, r.end]) });
      notify(t("Cut completed"), t("Created new asset"));
      go("library", { asset: result.assetId });
    } catch (e) {
      notify(t("Couldn't cut"), String(e));
    } finally {
      setCutBusy(false);
    }
  }, [asset, assetId, keepRanges]);

  const handleBack = useCallback(() => go("library"), []);

  const fmt = (ms: number) => clock(ms / 1000);

  // Keyboard shortcuts
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      // Ignore if the user is typing in a field or a contentEditable host, or if
      // a focused control (e.g. the scrub slider) already handled the key.
      if (e.defaultPrevented) return;
      const el = e.target as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable)) {
        return;
      }
      if (!asset) return;

      switch (e.code) {
        case "Space":
          e.preventDefault();
          handleTogglePlay();
          break;
        case "ArrowLeft":
          e.preventDefault();
          // Shift = big jump (30 s), plain = 5 s.
          handleSeek(Math.max(0, currentTime - (e.shiftKey ? 30000 : 5000)));
          break;
        case "ArrowRight":
          e.preventDefault();
          handleSeek(Math.min(duration, currentTime + (e.shiftKey ? 30000 : 5000)));
          break;
        case "ArrowUp":
          e.preventDefault();
          handleVolumeChange(Math.min(1, volume + 0.1));
          break;
        case "ArrowDown":
          e.preventDefault();
          handleVolumeChange(Math.max(0, volume - 0.1));
          break;
        case "KeyF":
          e.preventDefault();
          handleFullscreenToggle();
          break;
        case "KeyM":
          e.preventDefault();
          handleMuteToggle();
          break;
        case "BracketLeft":
          e.preventDefault();
          handleSpeedChange(Math.max(0.5, playbackRate - 0.25));
          break;
        case "BracketRight":
          e.preventDefault();
          handleSpeedChange(Math.min(2, playbackRate + 0.25));
          break;
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [asset, currentTime, duration, playing, volume, playbackRate, handleTogglePlay, handleSeek, handleVolumeChange, handleSpeedChange, handleFullscreenToggle, handleMuteToggle]);

  if (loading) {
    return (
      <main className="cp-main cp-player">
        <div className="cp-page cp-player-loading">
          <h2>{t("Loading player…")}</h2>
        </div>
      </main>
    );
  }

  if (error || !asset) {
    return (
      <main className="cp-main cp-player">
        <div className="cp-page cp-player-error">
          <h2>{t("Couldn't load asset")}</h2>
          <p>{error ?? t("Asset not found")}</p>
          <Button onClick={handleBack}>{t("Back to Library")}</Button>
        </div>
      </main>
    );
  }

  return (
    <main className="cp-main cp-player">
      <div className="cp-page">
        <div className="cp-page-head">
          <Button size="sm" variant="ghost" onClick={handleBack}>
            {t("Back")}
          </Button>
          <div className="cp-player-head-info">
            <b>{asset.title}</b>
            <span className="cp-player-id">#{assetId}</span>
          </div>
        </div>

        <div className="cp-player-body">
          {asset.type === "audio" ? (
            // Audio-only UI: full-length waveform, large play button, time display
            <div className="cp-player-audio">
              <div className="cp-player-audio-waveform" onClick={(e) => {
                const rect = e.currentTarget.getBoundingClientRect();
                const pct = (e.clientX - rect.left) / rect.width;
                const ms = pct * duration;
                handleSeek(ms);
              }}>
                {waveform.length > 0 && (
                  <div className="cp-player-waveform">
                    {waveform.map((peak, i) => (
                      <div
                        key={i}
                        className="cp-player-wave-bar"
                        style={{ height: `${Math.max(4, peak * 100)}%` }}
                      />
                    ))}
                  </div>
                )}
                <div
                  className="cp-player-audio-playhead"
                  style={{ left: `${duration > 0 ? (currentTime / duration) * 100 : 0}%` }}
                />
              </div>
              <div className="cp-player-audio-controls">
                <Button
                  variant={playing ? "secondary" : "primary"}
                  size="lg"
                  onClick={handleTogglePlay}
                  className="cp-player-audio-play-btn"
                >
                  <Icon icon={playing ? PauseIcon : PlayIcon} size={32} />
                </Button>
                <div className="cp-player-audio-time">
                  <span>{fmt(currentTime)}</span>
                  <span>/</span>
                  <span>{fmt(duration)}</span>
                </div>
                <div className="cp-player-audio-btns">
                  <IconButton
                    icon={ChevronLeftIcon}
                    label={t("Backward 5s")}
                    onClick={() => handleSeek(Math.max(0, currentTime - 5000))}
                  />
                  <IconButton
                    icon={ChevronRightIcon}
                    label={t("Forward 5s")}
                    onClick={() => handleSeek(Math.min(duration, currentTime + 5000))}
                  />
                  <IconButton
                    icon={muted || volume === 0 ? VolumeMute02Icon : Volume02Icon}
                    label={t("Volume")}
                    onClick={handleMuteToggle}
                  />
                  <input
                    type="range"
                    className="cp-player-volume"
                    value={volume}
                    onChange={(e) => handleVolumeChange(parseFloat(e.target.value))}
                    min={0}
                    max={1}
                    step={0.1}
                  />
                  <Select
                    size="sm"
                    value={String(playbackRate)}
                    onChange={(v) => handleSpeedChange(parseFloat(v))}
                    options={[
                      { value: "0.5", label: "0.5×" },
                      { value: "0.75", label: "0.75×" },
                      { value: "1", label: "1×" },
                      { value: "1.25", label: "1.25×" },
                      { value: "1.5", label: "1.5×" },
                      { value: "2", label: "2×" },
                    ]}
                  />
                </div>
              </div>
            </div>
          ) : (
            // Video UI (existing)
            <>
              <div className="cp-player-stage" ref={playerRootRef} data-fs={fullscreen ? "true" : undefined}>
              <div className="cp-player-video-wrap">
                <video
                  ref={videoRef}
                  src={mediaSrc}
                  controls={false}
                  playsInline
                  onTimeUpdate={handleTimeUpdate}
                  onLoadedMetadata={handleLoadedMetadata}
                  onPlay={handlePlay}
                  onPause={handlePause}
                  onDoubleClick={handleFullscreenToggle}
                  onError={() => notify(t("Playback error"), t("Couldn't play this video"))}
                />
                {!mediaSrc && (
                  <div className="cp-player-no-src">{t("Video source unavailable")}</div>
                )}
                {/* Center play affordance shown while paused (native feel). */}
                {mediaSrc && !playing && (
                  <button
                    type="button"
                    className="cp-player-stage-play"
                    aria-label={t("Play")}
                    onClick={handleTogglePlay}
                  >
                    <Icon icon={PlayIcon} size={40} />
                  </button>
                )}
              </div>

              <div className="cp-player-controls">
                <div className="cp-player-seekbar">
                  <div
                    ref={seekbarRef}
                    className="cp-player-scrub"
                    role="slider"
                    tabIndex={0}
                    aria-label={t("Seek")}
                    aria-valuemin={0}
                    aria-valuemax={Math.round(duration)}
                    aria-valuenow={Math.round(scrubMs ?? currentTime)}
                    aria-valuetext={fmt(scrubMs ?? currentTime)}
                    onPointerDown={beginScrub}
                    onPointerMove={moveScrub}
                    onPointerUp={endScrub}
                    onPointerCancel={cancelScrub}
                    onPointerLeave={() => setHoverMs(null)}
                    onKeyDown={(e) => {
                      const stepMs = e.shiftKey ? 30000 : 5000;
                      if (e.key === "ArrowLeft") {
                        e.preventDefault();
                        handleSeek(Math.max(0, currentTime - stepMs));
                      } else if (e.key === "ArrowRight") {
                        e.preventDefault();
                        handleSeek(Math.min(duration, currentTime + stepMs));
                      } else if (e.key === "Home") {
                        e.preventDefault();
                        handleSeek(0);
                      } else if (e.key === "End") {
                        e.preventDefault();
                        handleSeek(duration);
                      }
                    }}
                  >
                    <div className="cp-player-scrub-track">
                      <div
                        className="cp-player-scrub-fill"
                        style={{ width: `${duration > 0 ? ((scrubMs ?? currentTime) / duration) * 100 : 0}%` }}
                      />
                      {hoverMs !== null && duration > 0 && (
                        <div className="cp-player-scrub-hover" style={{ left: `${(hoverMs / duration) * 100}%` }} />
                      )}
                      <div
                        className="cp-player-scrub-thumb"
                        style={{ left: `${duration > 0 ? ((scrubMs ?? currentTime) / duration) * 100 : 0}%` }}
                      />
                    </div>
                    {hoverMs !== null && duration > 0 && (
                      <div className="cp-player-scrub-tip" style={{ left: `${(hoverMs / duration) * 100}%` }}>
                        {fmt(hoverMs)}
                      </div>
                    )}
                  </div>
                  <div className="cp-player-time">{fmt(scrubMs ?? currentTime)} / {fmt(duration)}</div>
                </div>

                <div className="cp-player-btns">
                  <IconButton
                    icon={SkipBackIcon}
                    label={t("Backward 5s")}
                    onClick={() => handleSeek(Math.max(0, currentTime - 5000))}
                  />
                  <Button variant={playing ? "secondary" : "primary"} size="lg" onClick={handleTogglePlay} className="cp-player-play-btn">
                    <Icon icon={playing ? PauseIcon : PlayIcon} size={24} />
                  </Button>
                  <IconButton
                    icon={SkipForwardIcon}
                    label={t("Forward 5s")}
                    onClick={() => handleSeek(Math.min(duration, currentTime + 5000))}
                  />
                  <IconButton
                    icon={muted || volume === 0 ? VolumeMute02Icon : Volume02Icon}
                    label={t("Volume")}
                    onClick={handleMuteToggle}
                  />
                  <IconButton
                    icon={SparklesIcon}
                    label={t("Replace audio…")}
                    onClick={() => handleReplaceAudio()}
                  />
                  <IconButton
                    icon={DeleteIcon}
                    label={t("Save audio only")}
                    variant="secondary"
                    onClick={() => handleSaveAudioOnly()}
                  />
                  <IconButton
                    icon={ImageIcon}
                    label={t("Save frame")}
                    variant="secondary"
                    onClick={handleSnapshot}
                  />
                  <IconButton
                    icon={ScissorIcon}
                    label={t("Split at playhead")}
                    variant="secondary"
                    onClick={handleSplit}
                    disabled={splitBusy || playing || currentTime < 1000 || duration - currentTime < 1000}
                  />
                  <IconButton
                    icon={abLoopActive ? RepeatIcon : ChevronLeftIcon}
                    label={abLoopActive ? t("AB-loop on") : t("AB-loop A→B")}
                    variant={abLoopActive ? "secondary" : "ghost"}
                    onClick={handleToggleAbLoop}
                  />
                  <IconButton
                    icon={abPointA !== null ? ChevronLeftIcon : null}
                    label={t("Set loop A")}
                    variant="secondary"
                    onClick={() => handleSetAbPoint("A")}
                    disabled={abLoopActive}
                  />
                  <IconButton
                    icon={abPointB !== null ? ChevronRightIcon : null}
                    label={t("Set loop B")}
                    variant="secondary"
                    onClick={() => handleSetAbPoint("B")}
                    disabled={abLoopActive || abPointA === null}
                  />
                  <input
                    type="range"
                    className="cp-player-volume"
                    value={volume}
                    onChange={(e) => handleVolumeChange(parseFloat(e.target.value))}
                    min={0}
                    max={1}
                    step={0.1}
                  />
                  <Select
                    size="sm"
                    value={String(playbackRate)}
                    onChange={(v) => handleSpeedChange(parseFloat(v))}
                    options={[
                      { value: "0.5", label: "0.5×" },
                      { value: "0.75", label: "0.75×" },
                      { value: "1", label: "1×" },
                      { value: "1.25", label: "1.25×" },
                      { value: "1.5", label: "1.5×" },
                      { value: "2", label: "2×" },
                    ]}
                  />
                  <IconButton
                    icon={fullscreen ? CollapseIcon : ExpandIcon}
                    label={fullscreen ? t("Exit fullscreen") : t("Fullscreen")}
                    onClick={handleFullscreenToggle}
                  />
                </div>
              </div>
              </div>
            </>
          )}

          {/* Trim panel */}
          <div className={`cp-player-trim ${showTrim ? "open" : ""}`}>
            <div className="cp-player-trim-head">
              <h3>{t("Trim & Cut")}</h3>
              <IconButton
                icon={showTrim ? CollapseIcon : ExpandIcon}
                label={showTrim ? t("Hide trim") : t("Show trim")}
                onClick={() => setShowTrim(!showTrim)}
              />
            </div>
            {showTrim && (
              <div className="cp-player-trim-body">
                <div className="cp-player-trim-range">
                  <label>
                    {t("In")}: <strong>{fmt(trimIn)}</strong>
                  </label>
                  <label>
                    {t("Out")}: <strong>{fmt(trimOut)}</strong>
                  </label>
                  <label>
                    {t("Duration")}: <strong>{fmt(Math.max(0, trimOut - trimIn))}</strong>
                  </label>
                </div>

                <div className="cp-player-trim-opts">
                  {asset.type !== "audio" && (
                    <label className="cp-player-trim-opt">
                      <input
                        type="checkbox"
                        checked={muteAudio}
                        onChange={(e) => setMuteAudio(e.target.checked)}
                      />
                      {t("Remove audio track")}
                    </label>
                  )}
                  <label className="cp-player-trim-opt">
                    <input
                      type="checkbox"
                      checked={preciseCut}
                      onChange={(e) => setPreciseCut(e.target.checked)}
                    />
                    {t("Precise cut")}
                  </label>
                </div>

                <div className="cp-player-trim-timeline" onClick={(e) => {
                  const rect = e.currentTarget.getBoundingClientRect();
                  const pct = (e.clientX - rect.left) / rect.width;
                  const ms = pct * duration;
                  if (e.shiftKey) setTrimOut(ms);
                  else setTrimIn(ms);
                }}>
                  <div className="cp-player-trim-track">
                    {waveform.length > 0 && (
                      <div className="cp-player-waveform" style={{ opacity: 0.7 }}>
                        {waveform.map((peak, i) => (
                          <div
                            key={i}
                            className="cp-player-wave-bar"
                            style={{ height: `${Math.max(4, peak * 100)}%` }}
                          />
                        ))}
                      </div>
                    )}
                    {silenceData?.silences?.map((s, i) => (
                      <div
                        key={i}
                        className="cp-player-silence"
                        style={{
                          left: `${(s.start / (duration / 1000)) * 100}%`,
                          width: `${((s.end - s.start) / (duration / 1000)) * 100}%`,
                        }}
                      />
                    ))}
                    {keepRanges.map((r, i) => (
                      <div
                        key={i}
                        className="cp-player-keep"
                        style={{
                          left: `${(r.start / (duration / 1000)) * 100}%`,
                          width: `${((r.end - r.start) / (duration / 1000)) * 100}%`,
                        }}
                      />
                    ))}
                    <div
                      className="cp-player-trim-handle in"
                      style={{ left: `${(trimIn / duration) * 100}%` }}
                    />
                    <div
                      className="cp-player-trim-handle out"
                      style={{ left: `${(trimOut / duration) * 100}%` }}
                    />
                    <div className="cp-player-trim-selection" style={{
                      left: `${(trimIn / duration) * 100}%`,
                      width: `${Math.max(0, (trimOut - trimIn) / duration) * 100}%`,
                    }} />
                    <div
                      className="cp-player-playhead"
                      style={{ left: `${(currentTime / duration) * 100}%` }}
                    />
                  </div>
                </div>

                <div className="cp-player-trim-actions">
                  <Button
                    size="sm"
                    onClick={handleTrim}
                    loading={trimBusy}
                    disabled={trimBusy || trimOut <= trimIn}
                  >
                    {t("Trim (new asset)")}
                  </Button>

                  {silenceData && (
                    <>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={handleSilenceScan}
                        loading={silenceBusy}
                      >
                        {t("Re-scan silences")}
                      </Button>
                      <input
                        type="number"
                        step="0.1"
                        min="0"
                        max="5"
                        value={silencePad}
                        onChange={(e) => setSilencePad(parseFloat(e.target.value))}
                        className="cp-player-pad"
                      />
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={handleCutRanges}
                        loading={cutBusy}
                        disabled={cutBusy || keepRanges.length === 0}
                      >
                        {t("Remove silences ({n})", { n: keepRanges.length })}
                      </Button>
                    </>
                  )}
                  {replacementAudio && (
                    <Button
                      size="sm"
                      onClick={handleTrimWithReplace}
                      loading={trimBusy}
                      disabled={trimBusy}
                    >
                      {replacementAudio && t("Replace audio ({file})", { file: replacementAudio.split("\\").pop() ?? replacementAudio })}
                    </Button>
                  )}
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </main>
  );
}

type Asset = {
  id: number;
  title: string;
  path: string;
  type: "video" | "audio" | "image" | "web";
  duration?: number;
  exists: boolean;
};

type SilenceData = {
  duration: number;
  pad: number;
  silences: { start: number; end: number }[];
  keep: { start: number; end: number }[];
};