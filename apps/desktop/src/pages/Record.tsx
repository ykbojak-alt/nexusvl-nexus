import { useCallback, useEffect, useState } from "react";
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
import { errText, invoke, reveal } from "@/lib/bridge";
import { bytes, clock, whenLabel } from "@/lib/format";
import { notify } from "@/lib/notify";
import { modKey } from "@/lib/os";
import { useApp } from "@/lib/store";
import type { Annotation, RecorderStatus, ScreenRecording } from "@/lib/types";
import { Icon } from "@/parts";
import { Topbar } from "@/shell/Topbar";

/// Screen recording through the external Capptivo app (experimental `recorderEnabled` flag).
/// Capptivo is a separate GUI app: the main flow is "Open Capptivo" → record there →
/// "Import recording" pulls the file into the Library. start/stop drive the sidecar
/// JSON protocol for recorder builds that support it. Selecting a recording opens its
/// annotations panel (timed text labels and highlight boxes, kept in
/// `<name>.annotations.json` next to the video; "Export video" burns them in via ffmpeg).
/// Hotkeys on this page: Ctrl/Cmd+Shift+R toggles recording, Delete removes the picked annotation.
export function Record() {
  const settings = useApp((s) => s.settings);
  const [status, setStatus] = useState<RecorderStatus | null>(null);
  const [items, setItems] = useState<ScreenRecording[]>([]);
  const [busy, setBusy] = useState<"" | "launch" | "start" | "stop" | "import">("");
  const [sel, setSel] = useState<ScreenRecording | null>(null);
  const [anns, setAnns] = useState<Annotation[]>([]);
  const [selAnn, setSelAnn] = useState<string | null>(null);
  const [annBusy, setAnnBusy] = useState<"" | "load" | "save" | "exp" | "imp" | "vid">("");
  const [subBusy, setSubBusy] = useState<"" | "tr" | "vid">("");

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
      const [st, list] = await Promise.all([invoke<RecorderStatus>("recorder_status"), invoke<ScreenRecording[]>("recorder_list")]);
      setStatus(st);
      setItems(list);
    } catch {
      // The feature flag is off or the backend predates the commands: the page just stays empty.
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // While the sidecar reports "recording", poll so the elapsed time and stop button stay live.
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
      await fn();
      if (ok) notify(ok);
      await refresh();
    } catch (e) {
      notify(t("Recording failed"), errText(e));
    } finally {
      setBusy("");
    }
  };

  const launch = () => act("launch", () => invoke("recorder_launch"), t("Capptivo opened"));
  const start = () => act("start", () => invoke("recorder_start", { spec: null }));
  const stop = () =>
    act("stop", async () => {
      const r = await invoke<{ importError?: string | null }>("recorder_stop");
      if (r?.importError) notify(t("Recording saved, but couldn't be added to Library"), r.importError);
      else notify(t("Recording saved"));
    });
  const pick = () =>
    act("import", async () => {
      const path = await invoke<string | null>("recorder_pick");
      if (!path) return;
      await invoke("recorder_import", { path });
      notify(t("Added to Library"));
    });

  const enabled = settings?.recorderEnabled ?? status?.enabled ?? false;
  const state = status?.status?.state ?? "idle";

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

  return (
    <main className="cp-main solo">
      <div className="cp-col cp-page">
        <Topbar title={t("Record")} sub={t("Screen recording with Capptivo")} />
        <div className="cp-page-in">
          <div className="cp-gen">
            <div className="cp-pane cp-gen-card">
              <div className="cp-gen-row">
                <Button onClick={launch} loading={busy === "launch"} disabled={!!busy || !enabled}>
                  {t("Open Capptivo")}
                </Button>
                {recording ? (
                  <Button variant="secondary" onClick={stop} loading={busy === "stop"} disabled={!!busy}>
                    {t("Stop recording")}
                  </Button>
                ) : (
                  <Button variant="secondary" onClick={start} loading={busy === "start"} disabled={!!busy || state === "unavailable"}>
                    {t("Start recording")}
                  </Button>
                )}
                <Button variant="secondary" onClick={pick} loading={busy === "import"} disabled={!!busy || !enabled}>
                  {t("Import recording…")}
                </Button>
                <span className="cp-gen-meta">
                  {state === "recording" ? (
                    <>
                      <Spinner size={12} /> {t("Recording…")}
                    </>
                  ) : state === "unavailable" ? (
                    t("Capptivo isn't installed or recorder_bin isn't set")
                  ) : (
                    t("Idle")
                  )}
                </span>
              </div>
              {status?.resolved && <code className="cp-gen-path">{status.resolved}</code>}
            </div>

            <div className="cp-pane">
              {items.length === 0 ? (
                <div className="cp-side-empty">{t("No recordings yet")}</div>
              ) : (
                items.map((r) => (
                  <div
                    key={r.id}
                    className="cp-side-row"
                    style={{ cursor: "pointer" }}
                    onClick={() => (sel?.id === r.id ? setSel(null) : void loadAnns(r))}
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
                  </div>
                ))
              )}
            </div>

            {sel && (
              <div className="cp-pane">
                <div className="cp-gen-row" style={{ justifyContent: "space-between" }}>
                  <b>{t("Annotations")}</b>
                  <span className="cp-gen-meta" style={{ display: "inline-flex", gap: 8 }}>
                    <Button size="sm" variant="secondary" onClick={exportAnns} loading={annBusy === "exp"} disabled={!!annBusy || anns.length === 0}>
                      {t("Export annotations…")}
                    </Button>
                    <Button size="sm" variant="secondary" onClick={importAnns} loading={annBusy === "imp"} disabled={!!annBusy}>
                      {t("Import annotations…")}
                    </Button>
                    <Button size="sm" onClick={exportVideo} loading={annBusy === "vid"} disabled={!!annBusy || anns.length === 0}>
                      {t("Export video with annotations")}
                    </Button>
                  </span>
                </div>
                <div className="cp-gen-meta" style={{ margin: "4px 0 8px" }}>
                  {sel.title} — {t("Ctrl/Cmd+Shift+R starts/stops recording · Delete removes the picked annotation")}
                </div>

                {anns.length === 0 ? (
                  <div className="cp-side-empty">{annBusy === "load" ? <Spinner size={14} /> : t("No annotations yet")}</div>
                ) : (
                  anns.map((a) => (
                    <div
                      key={a.id}
                      className="cp-side-row"
                      style={{ cursor: "pointer", outline: selAnn === a.id ? "1px solid var(--accent, #0a84ff)" : undefined }}
                      onClick={() => setSelAnn(selAnn === a.id ? null : a.id)}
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
                  ))
                )}

                <div className="cp-gen-params" style={{ marginTop: 10 }}>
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
                  {kind === "text" ? (
                    <TextArea
                      label={t("Text")}
                      placeholder={t("Annotation text")}
                      value={fText}
                      onChange={(e) => setFText(e.target.value)}
                      minRows={2}
                    />
                  ) : (
                    <div style={{ display: "flex", gap: 8 }}>
                      <NumberInput size="sm" label={t("Left")} value={fX} onValueChange={setFX} step={10} />
                      <NumberInput size="sm" label={t("Top")} value={fY} onValueChange={setFY} step={10} />
                      <NumberInput size="sm" label={t("Width")} value={fW} onValueChange={setFW} min={1} step={10} />
                      <NumberInput size="sm" label={t("Height")} value={fH} onValueChange={setFH} min={1} step={10} />
                    </div>
                  )}
                  <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                    <NumberInput size="sm" label={t("Starts at (s)")} value={fStart} onValueChange={setFStart} min={0} step={1} />
                    <NumberInput size="sm" label={t("Ends at (s)")} value={fEnd} onValueChange={setFEnd} min={0} step={1} optional />
                    <NumberInput size="sm" label={kind === "text" ? t("Font size") : t("Border")} value={fSize} onValueChange={setFSize} min={0} step={2} />
                    <TextField size="sm" label={t("Color")} value={fColor} onChange={(e) => setFColor(e.target.value)} placeholder="#FFD400" />
                  </div>
                  {kind === "box" && (
                    <Switch size="sm" label={t("Filled")} description={t("Filled draws a translucent highlight; off draws an outline")} checked={fFilled} onChange={(e) => setFFilled(e.target.checked)} />
                  )}
                  <div>
                    <Button size="sm" onClick={addAnn} disabled={annBusy === "save"}>
                      {t("Add annotation")}
                    </Button>
                  </div>
                </div>
              </div>
            )}

            {sel && (
              <div className="cp-pane">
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
            )}
          </div>
        </div>
      </div>
    </main>
  );
}
