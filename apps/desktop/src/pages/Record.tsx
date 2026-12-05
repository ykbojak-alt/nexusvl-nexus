import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { Delete02Icon, RecordIcon, Tag01Icon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { NumberInput } from "@/components/ui/number-input";
import { Select } from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { Switch } from "@/components/ui/switch";
import { TextArea } from "@/components/ui/text-area";
import { TextField } from "@/components/ui/text-field";
import { t } from "@/i18n";
import { errText, invoke, native, reveal } from "@/lib/bridge";
import { bytes, clock, whenLabel } from "@/lib/format";
import { go, useRoute } from "@/lib/route";
import { notify } from "@/lib/notify";
import { setSettings, useApp } from "@/lib/store";
import { modKey } from "@/lib/os";
import type { Annotation, RecorderPermissionSnapshot, RecorderStatus, ScreenRecording, RecorderSources, RecorderStartError } from "@/lib/types";
import { Icon } from "@/parts";
import { Topbar } from "@/shell/Topbar";
import { AreaPicker } from "./record/AreaPicker";
import { PermissionPanel } from "./record/PermissionPanel";
import { AnnotationStage } from "./record/AnnotationStage";
import { CaptureOptions } from "./record/CaptureOptions";
import { RecordingView } from "./record/RecordingView";
import { DEFAULT_CAPTURE, toSpec, type CaptureConfig, type Rect } from "./record/types";
import "./record/record.css";

/// Screen recording with the built-in native recorder. Selecting a recording
/// opens its annotations panel (timed text labels and highlight boxes, kept in
/// `<name>.annotations.json` next to the video; "Export video" burns them in via ffmpeg).
/// Hotkeys on this page: Ctrl/Cmd+Shift+R toggles recording, Delete removes the picked annotation.
export function Record() {
  const [status, setStatus] = useState<RecorderStatus | null>(null);
  const [items, setItems] = useState<ScreenRecording[]>([]);
  const [busy, setBusy] = useState<"" | "start" | "stop" | "import" | "replay">("");
  const [sel, setSel] = useState<ScreenRecording | null>(null);
  const [anns, setAnns] = useState<Annotation[]>([]);
  const [selAnn, setSelAnn] = useState<string | null>(null);
  const [annBusy, setAnnBusy] = useState<"" | "load" | "save" | "exp" | "imp" | "vid">("");
  const [subBusy, setSubBusy] = useState<"" | "tr" | "vid">("");

  // Capture options (what Start recording sends as RecordingSpec) and the overlay states.
  const [capture, setCapture] = useState<CaptureConfig>(DEFAULT_CAPTURE);
  const [picking, setPicking] = useState(false);
  const [paused, setPaused] = useState(false);
  const [playheadMs, setPlayheadMs] = useState(0);

  // Recorder sources state (displays, windows, mics)
  const [sources, setSources] = useState<RecorderSources>({
    supported: false,
    native: false,
    sources: [],
    devices: [],
    microphones: [],
  });

  // Permissions snapshot state
  const [permissions, setPermissions] = useState<RecorderPermissionSnapshot | null>(null);
  const [permBusy, setPermBusy] = useState<"" | "request" | "open" | "relaunch">("");
  const [startError, setStartError] = useState<RecorderStartError | null>(null);

  // Annotation form (seconds in the UI, ms on the wire).
  const [kind, setKind] = useState<"text" | "box">("text");
  const [fText, setFText] = useState("");
  const [fStart, setFStart] = useState<number | null>(0);
  const [fEnd, setFEnd] = useState<number | null>(null);
  const [fX, setFX] = useState<number | null>(40);
  const [fY, setFY] = useState<number | null>(40);
  const [fW, setFW] = useState<number | null>(200);
  const [fH, setFH] = useState<number | null>(80);
  const [fSize, setFSize] = useState<number | null>(36);
  const [fColor, setFColor] = useState("#FFD400");
  const [fFilled, setFFilled] = useState(true);

  const refresh = useCallback(async () => {
    try {
      const [st, list, perms] = await Promise.all([
        invoke<RecorderStatus>("recorder_status"),
        invoke<ScreenRecording[]>("recorder_list"),
        invoke<RecorderPermissionSnapshot>("recorder_permissions").catch(() => null),
      ]);
      setStatus(st);
      setItems(list);
      if (perms) setPermissions(perms);
    } catch {
      // The feature flag is off or the backend predates the commands: the page just stays empty.
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // While the recorder reports "recording", poll so the elapsed time and stop button stay live.
  const recording = status?.status?.state === "recording";
  useEffect(() => {
    if (!recording) return;
    const id = setInterval(() => void refresh(), 2000);
    return () => clearInterval(id);
  }, [recording, refresh]);

  const act = async (kind: typeof busy, fn: () => Promise<unknown>, ok?: string) => {
    if (busy) return;
    setBusy(kind);
    try {
      const result = await fn();
      // Handle structured RecorderStartError
      if (result && typeof result === 'object' && 'code' in result && 'recovery' in result) {
        const err = result as RecorderStartError;
        setStartError(err);
        if (err.code === 'permission_denied') {
          notify(t("Recording denied"), t("Permission was denied. Open settings to enable camera/mic?"));
          if (err.permission && err.recovery === 'open_settings') {
            setPermBusy("open");
            await invoke(`recorder_open_${err.permission}_settings`);
            setPermBusy("");
          }
        } else if (err.code === 'permission_not_determined') {
          notify(t("Permission not determined"), t("Requesting permission..."));
          if (err.recovery === 'request_permission') {
            setPermBusy("request");
            await invoke(`recorder_request_${err.permission}_permission`);
            setPermBusy("");
          }
        } else if (err.code === 'permission_restart_required') {
          notify(t("Permission restart required"), t("Relaunch NexusVL to apply permission changes."));
        } else if (err.code === 'picker_cancelled') {
          notify(t("Screen sharing was cancelled"), t("User cancelled screen sharing."));
        } else if (err.code === 'source_unavailable') {
          notify(t("Source unavailable"), t("The selected source is no longer available."));
        } else if (err.code === 'device_unavailable') {
          notify(t("Device unavailable"), t("The selected device is no longer available."));
        } else if (err.code === 'internal') {
          // Native capture backend failed (e.g. WGC). User sees a recovery hint;
          // there is no fallback path, so don't promise one.
          notify(t("Native capture failed"), t("Recording unavailable on this build"));
        } else if (err.code === 'unsupported') {
          notify(t("Unsupported"), t("The selected configuration is not supported."));
        } else if (err.code === 'busy') {
          notify(t("Recorder busy"), t("The recorder is currently busy. Try again later."));
        } else if (err.code === 'invalid_spec') {
          notify(t("Invalid spec"), t("The recording specification is invalid."));
        } else {
          notify(t("Recording failed"), err.message ?? t("Unknown error"));
        }
        setStartError(err);
      } else if (ok) {
        setStartError(null);
        notify(ok);
      }
      await refresh();
    } catch (e) {
      // Generic fallback — show structured error if available
      const maybeErr = e as RecorderStartError;
      if (maybeErr && maybeErr.code) {
        if (maybeErr.code === 'permission_denied') {
          notify(t("Recording denied"), t("Permission was denied. Open settings to enable camera/mic?"));
        } else if (maybeErr.code === 'permission_not_determined') {
          notify(t("Permission not determined"), t("Request permission?"));
        } else if (maybeErr.code === 'permission_restart_required') {
          notify(t("Permission restart required"), t("Relaunch NexusVL."));
        } else if (maybeErr.code === 'source_unavailable') {
          notify(t("Source unavailable"), t("The selected source is no longer available."));
        } else if (maybeErr.code === 'device_unavailable') {
          notify(t("Device unavailable"), t("The selected device is no longer available."));
        } else if (maybeErr.code === 'unsupported') {
          notify(t("Unsupported"), t("The selected configuration is not supported."));
        } else if (maybeErr.code === 'busy') {
          notify(t("Recorder busy"), t("The recorder is currently busy. Try again later."));
        } else if (maybeErr.code === 'internal') {
          // Native capture backend failed (e.g. WGC on Windows). Show a recovery
          // hint; there is no fallback path, so don't promise one.
          notify(t("Native capture failed"), t("Recording unavailable on this build"));
        } else if (maybeErr.code === 'invalid_spec') {
          notify(t("Invalid spec"), t("The recording specification is invalid."));
        } else {
          notify(t("Recording failed"), errText(e));
        }
        setStartError(maybeErr);
      } else {
        setStartError(null);
        notify(t("Recording failed"), errText(e));
      }
    } finally {
      setBusy("");
    }
  };

  const start = () => {
    // Clear stale permissions snapshot so the panel re-fetches fresh state on
    // the next recording attempt (MED: denied vs no-device distinction).
    setPermissions(null);
    return act("start", () => invoke("recorder_start", { spec: toSpec(capture) }));
  };
  const stop = () =>
    act("stop", async () => {
      setPaused(false);
      const r = await invoke<{ importError?: string | null }>("recorder_stop");
      if (r?.importError) notify(t("Recording saved, but couldn't be added to Library"), r.importError);
      else notify(t("Recording saved"));
    });
  // W-070.19b: save the rolling replay buffer to a project + Library entry
  // without stopping the recording. Returns the saved duration for a toast.
  const saveReplay = (includeAudio: boolean) =>
    act("replay", async () => {
      try {
        const r = await invoke<{ projectId?: string; durationMs?: number; importError?: string | null }>(
          "recorder_replay_save",
          { includeAudio },
        );
        if (r?.importError) notify(t("Replay saved, but couldn't be added to Library"), r.importError);
        else notify(t("Replay saved"));
        await refresh();
      } catch (e) {
        notify(t("Couldn't save replay"), String(e));
      }
    });
  const pick = () =>
    act("import", async () => {
      // recorder_import_file opens the file dialog on the backend, imports the
      // picked file and remembers it; returns the new asset id or null on cancel.
      const assetId = await invoke<number | null>("recorder_import_file");
      if (assetId == null) return;
      notify(t("Added to Library"));
      await refresh();
    });

  const enabled = status?.enabled ?? true;
  const state = status?.status?.state ?? "idle";
  const nativeEngine = status?.native ?? false;
  const hotkeyAccel = useApp((s) => s.settings?.recorderHotkey ?? "");

  // OS-wide hotkey results (hotkey.rs emits after each toggle): refresh the
  // status and surface start failures — the combo works with the window in
  // the background, so the page can't rely on its own invoke path.
  useEffect(() => {
    if (!native) return;
    const un = listen<{ ok?: boolean; error?: unknown; action?: string }>("nexusvl://recorder-hotkey", (e) => {
      const p = e.payload;
      if (p?.ok === false) notify(t("Recording failed"), typeof p.error === "string" ? p.error : t("Unknown error"));
      void refresh();
    });
    return () => {
      void un.then((f) => f());
    };
  }, [refresh]);

  // ---------- Annotations ----------

  const loadAnns = useCallback(async (r: ScreenRecording) => {
    setSel(r);
    setSelAnn(null);
    setAnnBusy("load");
    try {
      setAnns(await invoke<Annotation[]>("recorder_annotations_list", { path: r.path }));
    } catch (e) {
      notify(t("Couldn't load annotations"), errText(e));
      setAnns([]);
    } finally {
      setAnnBusy("");
    }
  }, []);

  const writeAnns = useCallback(
    async (next: Annotation[]) => {
      if (!sel) return;
      setAnnBusy("save");
      try {
        setAnns(await invoke<Annotation[]>("recorder_annotations_write", { path: sel.path, anns: next }));
      } catch (e) {
        notify(t("Couldn't save annotations"), errText(e));
      } finally {
        setAnnBusy("");
      }
    },
    [sel],
  );

  const addAnn = () => {
    if (!sel) return;
    const s = Math.max(0, Math.round((fStart ?? 0) * 1000));
    const e = fEnd != null && fEnd > (fStart ?? 0) ? Math.round(fEnd * 1000) : null;
    const base = {
      id: "",
      startMs: s,
      endMs: e,
      x: Math.round(fX ?? 0),
      y: Math.round(fY ?? 0),
      color: fColor || "#FFD400",
      filled: fFilled,
    };
    const ann: Annotation =
      kind === "text"
        ? { ...base, kind: "text", text: fText, w: 0, h: 0, size: Math.round(fSize ?? 36) }
        : { ...base, kind: "box", text: "", w: Math.round(fW ?? 0), h: Math.round(fH ?? 0), size: Math.round(fSize ?? 0) };
    if (kind === "text" && !ann.text.trim()) {
      notify(t("Couldn't save annotations"), t("The text is empty"));
      return;
    }
    if (kind === "box" && (ann.w <= 1 || ann.h <= 1)) {
      notify(t("Couldn't save annotations"), t("The box is too small"));
      return;
    }
    void writeAnns([...anns, ann]);
    setFText("");
  };

  const removeAnn = (id: string) => {
    setSelAnn(null);
    void writeAnns(anns.filter((a) => a.id !== id));
  };

  const exportAnns = async () => {
    if (!sel || annBusy) return;
    setAnnBusy("exp");
    try {
      const out = await invoke<string | null>("recorder_annotations_export", { path: sel.path });
      if (out) notify(t("Annotations exported"));
    } catch (e) {
      notify(t("Couldn't save annotations"), errText(e));
    } finally {
      setAnnBusy("");
    }
  };

  const importAnns = async () => {
    if (!sel || annBusy) return;
    setAnnBusy("imp");
    try {
      const list = await invoke<Annotation[]>("recorder_annotations_import", { path: sel.path });
      setAnns(list);
      notify(t("Annotations imported"));
    } catch (e) {
      notify(t("Couldn't load annotations"), errText(e));
    } finally {
      setAnnBusy("");
    }
  };

  const exportVideo = async () => {
    if (!sel || annBusy) return;
    setAnnBusy("vid");
    try {
      const r = await invoke<{ assetId?: number | null }>("recorder_export_annotated", { path: sel.path });
      notify(t("Added to Library"));
      if (r?.assetId != null) void refresh();
    } catch (e) {
      notify(t("Recording failed"), errText(e));
    } finally {
      setAnnBusy("");
    }
  };

  // ---------- Subtitles (M3) ----------

  const transcribe = async () => {
    if (!sel || subBusy) return;
    setSubBusy("tr");
    try {
      const r = await invoke<{ cues?: number; lang?: string }>("recorder_transcribe", { path: sel.path, lang: null });
      notify(t("Subtitles saved"), r?.lang ? `${r.cues ?? 0} · ${r.lang}` : undefined);
      await refresh();
    } catch (e) {
      notify(t("Recording failed"), errText(e));
    } finally {
      setSubBusy("");
    }
  };

  const exportSubtitled = async () => {
    if (!sel || subBusy) return;
    setSubBusy("vid");
    try {
      const r = await invoke<{ assetId?: number | null }>("recorder_export_subtitled", { path: sel.path });
      notify(t("Added to Library"));
      if (r?.assetId != null) void refresh();
    } catch (e) {
      notify(t("Recording failed"), errText(e));
    } finally {
      setSubBusy("");
    }
  };

  // Page hotkeys: Ctrl/Cmd+Shift+R toggles recording; Delete removes the picked annotation.
  useEffect(() => {
    const f = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (el?.closest("input, textarea, select, [contenteditable]")) return;
      if (modKey(e) && e.shiftKey && e.key.toLowerCase() === "r") {
        e.preventDefault();
        if (recording) void stop();
        else void start();
      } else if ((e.key === "Delete" || e.key === "Backspace") && selAnn && sel) {
        e.preventDefault();
        removeAnn(selAnn);
      }
    };
    addEventListener("keydown", f);
    return () => removeEventListener("keydown", f);
  });

  const annLabel = (a: Annotation) => {
    const from = clock(a.startMs / 1000);
    const to = a.endMs != null ? clock(a.endMs / 1000) : t("end");
    const what = a.kind === "text" ? `“${a.text}”` : t("Rectangle");
    return `${what} · ${from}–${to}`;
  };

  const resolvedForArea = capture.kind === "area" && capture.area ? `${Math.round(capture.area.w)} × ${Math.round(capture.area.h)}` : null;
  const capW = capture.area ? Math.round(capture.area.w) : 1920;
  const capH = capture.area ? Math.round(capture.area.h) : 1080;

  return (
    <main className="cp-main solo">
      <div className="cp-col cp-page">
        <Topbar
          title={sel ? t("Annotations") : recording ? t("Recording") : t("Record")}
          sub={sel ? `${sel.title} · ${clock(sel.durationMs / 1000)}` : recording ? t("Recording") : t("Screen recording")}
          end={
            sel ? (
              <Button size="sm" variant="ghost" onClick={() => setSel(null)}>
                {t("Back")}
              </Button>
            ) : undefined
          }
        />
        <div className="cp-page-in">
          {sel ? (
            <div className="cp-rec">
              <div className="cp-rec-annwrap">
                <AnnotationStage
                  annotations={anns}
                  selectedId={selAnn}
                  durationMs={sel.durationMs}
                  playheadMs={playheadMs}
                  onSelect={(id) => {
                    setSelAnn(id);
                    const a = anns.find((x) => x.id === id);
                    if (a) setPlayheadMs(a.startMs);
                  }}
                  onSeek={setPlayheadMs}
                />
                <div className="cp-pane cp-rec-inspector">
                  <div className="head">
                    <b>{t("New annotation")}</b>
                    <span className="cp-gen-meta num">{`at ${clock(playheadMs / 1000)}`}</span>
                  </div>
                  <div className="cp-rec-row2">
                    <Select
                      size="sm"
                      label={t("Kind")}
                      value={kind}
                      onChange={(v) => setKind(v as "text" | "box")}
                      options={[
                        { value: "text", label: t("Text") },
                        { value: "box", label: t("Rectangle") },
                      ]}
                    />
                  </div>
                  {kind === "text" ? (
                    <TextArea label={t("Text")} placeholder={t("Annotation text")} value={fText} onChange={(e) => setFText(e.target.value)} minRows={2} />
                  ) : (
                    <div className="cp-rec-row2">
                      <NumberInput size="sm" label={t("Left")} value={fX} onValueChange={setFX} step={10} />
                      <NumberInput size="sm" label={t("Top")} value={fY} onValueChange={setFY} step={10} />
                      <NumberInput size="sm" label={t("Width")} value={fW} onValueChange={setFW} min={1} step={10} />
                      <NumberInput size="sm" label={t("Height")} value={fH} onValueChange={setFH} min={1} step={10} />
                    </div>
                  )}
                  <div className="cp-rec-row2">
                    <NumberInput size="sm" label={t("Starts")} value={fStart} onValueChange={setFStart} min={0} step={1} />
                    <NumberInput size="sm" label={t("Ends")} value={fEnd} onValueChange={setFEnd} min={0} step={1} optional />
                  </div>
                  <div className="cp-rec-row2">
                    <NumberInput size="sm" label={kind === "text" ? t("Font size") : t("Border")} value={fSize} onValueChange={setFSize} min={0} step={2} />
                    <TextField
                      size="sm"
                      label={
                        <span className="cp-rec-swatch">
                          {t("Color")} <i style={{ background: fColor }} />
                        </span>
                      }
                      value={fColor}
                      onChange={(e) => setFColor(e.target.value)}
                      placeholder="#FFD400"
                    />
                  </div>
                  {kind === "box" && (
                    <Switch
                      size="sm"
                      label={t("Filled")}
                      description={t("Filled draws a translucent highlight; off draws an outline")}
                      checked={fFilled}
                      onChange={(e) => setFFilled(e.target.checked)}
                    />
                  )}
                  <div className="foot">
                    <Button className="grow" size="sm" onClick={addAnn} disabled={annBusy === "save"}>
                      {t("Add annotation")}
                    </Button>
                  </div>

                  <div className="cp-gen-row" style={{ marginTop: 2, gap: 8 }}>
                    <Button size="sm" variant="secondary" onClick={exportAnns} loading={annBusy === "exp"} disabled={!!annBusy || anns.length === 0}>
                      {t("Export annotations…")}
                    </Button>
                    <Button size="sm" variant="secondary" onClick={importAnns} loading={annBusy === "imp"} disabled={!!annBusy}>
                      {t("Import annotations…")}
                    </Button>
                  </div>
                  <Button size="sm" onClick={exportVideo} loading={annBusy === "vid"} disabled={!!annBusy || anns.length === 0}>
                    {t("Export video with annotations")}
                  </Button>
                  <div className="note">{t("Export burns annotations into the video (ffmpeg drawtext / drawbox).")}</div>
                </div>
              </div>

              {anns.length > 0 && (
                <div className="cp-pane">
                  {anns.map((a) => (
                    <div
                      key={a.id}
                      className="cp-side-row"
                      style={{ cursor: "pointer", outline: selAnn === a.id ? "1px solid var(--accent, #0a84ff)" : undefined }}
                      onClick={() => {
                        setSelAnn(selAnn === a.id ? null : a.id);
                        setPlayheadMs(a.startMs);
                      }}
                    >
                      <span className="glyph">
                        <Icon icon={Tag01Icon} size={15} />
                      </span>
                      <span className="t">
                        {annLabel(a)}
                        <span className="trail">{a.kind === "text" ? a.text : `${Math.round(a.w)}×${Math.round(a.h)}`}</span>
                      </span>
                      <IconButton
                        icon={Delete02Icon}
                        label={t("Delete annotation")}
                        size="sm"
                        onClick={(e) => {
                          e.stopPropagation();
                          removeAnn(a.id);
                        }}
                      />
                    </div>
                  ))}
                </div>
              )}
              {anns.length === 0 && annBusy === "load" && <div className="cp-side-empty">{<Spinner size={14} />}</div>}

              <div className="cp-pane" style={{ padding: 16 }}>
                <div className="cp-gen-row" style={{ justifyContent: "space-between" }}>
                  <b>{t("Subtitles")}</b>
                  <span className="cp-gen-meta" style={{ display: "inline-flex", gap: 8 }}>
                    <Button size="sm" variant="secondary" onClick={transcribe} loading={subBusy === "tr"} disabled={!!subBusy}>
                      {sel.hasSubtitles ? t("Transcribe again") : t("Transcribe speech")}
                    </Button>
                    <Button size="sm" onClick={exportSubtitled} loading={subBusy === "vid"} disabled={!!subBusy || !sel.hasSubtitles}>
                      {t("Export video with subtitles")}
                    </Button>
                  </span>
                </div>
                <div className="cp-gen-meta" style={{ margin: "4px 0 0" }}>
                  {status?.whisper && !status.whisper.available
                    ? t("Speech recognition isn't installed — set it up in Settings")
                    : status?.whisper && !status.whisper.modelReady
                      ? t("The recognition model isn't downloaded yet — it downloads on first use")
                      : sel.hasSubtitles
                        ? t("Subtitles are saved next to the video (.srt and .vtt) and searchable in Library")
                        : t("Transcription writes .srt/.vtt next to the video and makes the text searchable")}
                </div>
              </div>
            </div>
          ) : recording ? (
            <RecordingView
              startedAt={status?.status?.started_at}
              width={capW}
              height={capH}
              fps={capture.fps}
              audio={capture.audio}
              faceCam={capture.faceCam}
              paused={paused}
              replayAvailable={!!status?.replayAvailable}
              onPause={() => setPaused((p) => !p)}
              onAnnotate={() => notify(t("Stop the recording to add annotations"))}
              onSaveReplay={saveReplay}
              onStop={stop}
            />
          ) : (
            <div className="cp-rec">
              <div className="cp-pane cp-rec-hero">
                <h2>{t("Record your screen")}</h2>
                <p>{t("Capture a display, a window, or a custom area. Annotate afterwards. Everything stays on your device.")}</p>
                <div className="cp-rec-actions">
                  <Button onClick={start} loading={busy === "start"} disabled={!!busy || state === "unavailable"} icon={<Icon icon={RecordIcon} size={15} stroke={2} />}>
                    {t("Start recording")}
                  </Button>
                  <Button variant="secondary" onClick={pick} loading={busy === "import"} disabled={!!busy || !enabled}>
                    {t("Import recording…")}
                  </Button>
                  <span className="cp-gen-meta">
                    {state === "unavailable" ? t("Recorder unavailable") : <>{t("Ready")} · {t("Ctrl/Cmd+Shift+R")}</>}
                    {nativeEngine && <span> · native</span>}
                  </span>
                </div>
                <HotkeyRow accel={hotkeyAccel} />
              </div>

              <CaptureOptions
                config={capture}
                onChange={(patch) => setCapture((c) => ({ ...c, ...patch }))}
                onPickArea={() => setPicking(true)}
                areaLabel={resolvedForArea}
              />

              {permissions && (
                <PermissionPanel
                  snapshot={permissions}
                  onRequest={async (k) => { setPermBusy("request"); try { await invoke(`recorder_request_${k}_permission`); } finally { setPermBusy(""); } }}
                  onOpenSettings={async (k) => { setPermBusy("open"); try { await invoke(`recorder_open_${k}_settings`); } finally { setPermBusy(""); } }}
                  onRelaunch={async () => { setPermBusy("relaunch"); try { await invoke("recorder_relaunch"); } finally { setPermBusy(""); } }}
                />
              )}

              <div className="cp-pane cp-rec-recent">
                <div className="head">
                  <b>{t("Recent recordings")}</b>
                  <span className="cp-gen-meta num">{items.length}</span>
                </div>
                {items.length === 0 ? (
                  <div className="cp-side-empty">{t("No recordings yet")}</div>
                ) : (
                  items.map((r) => (
                    <div
                      key={r.id}
                      className="cp-side-row"
                      style={{ cursor: "pointer" }}
                      onClick={() => void loadAnns(r)}
                    >
                      <span className="glyph">
                        <Icon icon={RecordIcon} size={15} />
                      </span>
                      <span className="t">
                        {r.title}
                        <span className="trail num">
                          {whenLabel(r.startedAt)} · {clock(r.durationMs / 1000)} · {bytes(r.bytes)}
                        </span>
                      </span>
                      <button
                        className="cp-side-link"
                        onClick={(e) => {
                          e.stopPropagation();
                          reveal(r.path);
                        }}
                      >
                        {t("Show in folder")}
                      </button>
                      {r.projectId && (
                        <Button
                          variant="secondary"
                          size="sm"
                          onClick={(e) => {
                            e.stopPropagation();
                            void go("editor", { projectId: r.projectId! });
                          }}
                          disabled={!!busy || !enabled}
                          title={t("Open this recording in the editor")}
                        >
                          {t("Open editor")}
                        </Button>
                      )}
                    </div>
                  ))
                )}
              </div>
            </div>
          )}
        </div>
      </div>

      {picking && (
        <AreaPicker
          initial={capture.area}
          onCancel={() => setPicking(false)}
          onConfirm={(r: Rect) => {
            setCapture((c) => ({ ...c, kind: "area", area: r }));
            setPicking(false);
          }}
          displays={sources.native ? sources.sources.map((s) => ({ id: s.id, title: s.title, width: s.width, height: s.height, isPrimary: s.isPrimary })) : undefined}
          selectedDisplayId={sources.native ? sources.sourceId ?? null : null}
          onSelectDisplay={(id) => setCapture((c) => ({ ...c, sourceId: id }))}
        />
      )}
    </main>
  );
}

// OS-wide record hotkey (W-070.19): accelerator from Settings.recorderHotkey,
// applied live by hotkey.rs. Click → capture the next chord; Esc cancels.
// Requires at least one modifier so a plain key can't start recording globally.
function HotkeyRow({ accel }: { accel: string }) {
  const [capturing, setCapturing] = useState(false);
  useEffect(() => {
    if (!capturing) return;
    const f = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setCapturing(false);
        return;
      }
      if (["Control", "Alt", "Shift", "Meta"].includes(e.key)) return; // wait for the full chord
      const mods: string[] = [];
      if (e.ctrlKey || e.metaKey) mods.push(e.ctrlKey ? "Ctrl" : "CmdOrCtrl");
      if (e.altKey) mods.push("Alt");
      if (e.shiftKey) mods.push("Shift");
      const key = e.key.length === 1 ? e.key.toUpperCase() : e.key;
      if (mods.length === 0 || !/^[A-Z0-9]$|^F([1-9]|1[0-9]|2[0-4])$/.test(key)) {
        notify(t("Add a modifier (Ctrl, Alt or Shift) and a letter, digit or F-key"));
        return;
      }
      setCapturing(false);
      void setSettings({ recorderHotkey: [...mods, key].join("+") });
    };
    window.addEventListener("keydown", f, true);
    return () => window.removeEventListener("keydown", f, true);
  }, [capturing]);
  return (
    <div className="cp-gen-row" style={{ marginTop: 10, gap: 8, alignItems: "center", flexWrap: "wrap" }}>
      <span className="cp-gen-meta">{t("Global hotkey")}</span>
      {capturing ? (
        <span className="cp-gen-meta">{t("Press shortcut…")}</span>
      ) : (
        <Button size="sm" variant="secondary" onClick={() => setCapturing(true)}>
          {accel || t("Set hotkey…")}
        </Button>
      )}
      {accel && !capturing && (
        <Button size="sm" variant="ghost" onClick={() => void setSettings({ recorderHotkey: "" })}>
          {t("Off")}
        </Button>
      )}
      <span className="cp-gen-meta">{t("Starts or stops recording from any app")}</span>
    </div>
  );
}
