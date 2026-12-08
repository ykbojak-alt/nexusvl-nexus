import { t } from "@/i18n";
import { useMemo, useState } from "react";
import { invoke } from "@/lib/bridge";
import { Icon } from "@/parts";
import { Download01Icon, Upload01Icon } from "@hugeicons/core-free-icons";
import { addLayer, clipOutEndMs, newTextClip, type TrackClip, type TrackLayer } from "../tracks";

// W-073-P5a: Concat Captions page (spec 05-text-captions.md §Captions
// sheet). Import .srt → one text clip per cue on the caption lane;
// Export → every text clip on the timeline back to canonical SubRip.
// Cue↔clip mapping is 1:1 in time; clip text keeps \n line breaks.

type SrtCue = { startMs: number; endMs: number; text: string };

const pad = (n: number, w = 2) => String(n).padStart(w, "0");

/** SubRip timestamp `HH:MM:SS,mmm`. */
export function srtTimestamp(ms: number): string {
  const v = Math.max(0, Math.round(ms));
  const h = Math.floor(v / 3_600_000);
  const m = Math.floor(v / 60_000) % 60;
  const s = Math.floor(v / 1000) % 60;
  const f = v % 1000;
  return `${pad(h)}:${pad(m)}:${pad(s)},${pad(f, 3)}`;
}

/** Canonical SubRip body for a set of cues (1-based indexes). */
export function srtSerialize(cues: SrtCue[]): string {
  return cues
    .map((c, i) => `${i + 1}\n${srtTimestamp(c.startMs)} --> ${srtTimestamp(c.endMs)}\n${c.text}`)
    .join("\n\n")
    .concat("\n");
}

/** All clips carrying a text payload, sorted by timeline start. */
export function captionClips(layers: TrackLayer[]): { clip: TrackClip; startMs: number; endMs: number }[] {
  return layers
    .flatMap((l) => l.clips)
    .filter((c) => c.text != null && c.text.text.trim() !== "")
    .map((c) => ({ clip: c, startMs: c.timelineStartMs, endMs: Math.max(c.timelineStartMs + 1, clipOutEndMs(c)) }))
    .sort((a, b) => a.startMs - b.startMs);
}

export function CaptionsPane({
  layers,
  onLayersChange,
  busy,
  projectId,
  captionStyles,
}: {
  layers?: TrackLayer[];
  onLayersChange?: (next: TrackLayer[]) => void;
  busy?: boolean;
  /** Enables "From transcript" — reads the project's captions.json. */
  projectId?: string;
  /** Named caption styles (layers doc textClipStyles) for imported clips. */
  captionStyles?: Record<string, unknown>;
}) {
  const [msg, setMsg] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const [style, setStyle] = useState<string>("");
  const clips = useMemo(() => captionClips(layers ?? []), [layers]);
  const disabled = busy || working || !layers || !onLayersChange;
  const styleNames = useMemo(
    () => Object.keys(captionStyles ?? {}).sort(),
    [captionStyles],
  );

  /** One text clip per cue on the first text layer (created as needed). */
  const applyCues = (cues: SrtCue[]) => {
    const newClips = cues.map((c) => {
      const clip = newTextClip(c.text, Math.max(1, c.endMs - c.startMs), c.startMs);
      if (style) clip.text = { ...clip.text!, style };
      return clip;
    });
    const base = layers!;
    const textLayer = base.find((l) => l.kind === "text");
    let next: TrackLayer[];
    if (textLayer) {
      next = base.map((l) =>
        l.id === textLayer.id ? { ...l, clips: [...l.clips, ...newClips] } : l,
      );
    } else {
      next = addLayer(base, "text", t("Captions"));
      const nl = next[next.length - 1];
      next = next.map((l) => (l.id === nl.id ? { ...l, clips: newClips } : l));
    }
    onLayersChange!(next);
  };

  const importSrt = async () => {
    if (disabled) return;
    setWorking(true);
    setMsg(null);
    try {
      const path = await invoke<string | null>("recorder_project_srt_pick");
      if (!path) return;
      const cues = await invoke<SrtCue[]>("recorder_project_srt_read", { path });
      if (!cues.length) {
        setMsg(t("No captions found in the file"));
        return;
      }
      applyCues(cues);
      setMsg(t("{count} captions imported", { count: cues.length }));
    } catch (e) {
      setMsg(t("Couldn't import captions") + `: ${String(e)}`);
    } finally {
      setWorking(false);
    }
  };

  const importTranscript = async () => {
    if (disabled || !projectId) return;
    setWorking(true);
    setMsg(null);
    try {
      const cues = await invoke<SrtCue[] | null>("recorder_project_captions_get", { projectId });
      if (!cues || !cues.length) {
        setMsg(t("Transcribe the project first to get captions"));
        return;
      }
      applyCues(cues);
      setMsg(t("{count} captions imported", { count: cues.length }));
    } catch (e) {
      setMsg(t("Couldn't import captions") + `: ${String(e)}`);
    } finally {
      setWorking(false);
    }
  };

  const exportSrt = async () => {
    if (disabled) return;
    setWorking(true);
    setMsg(null);
    try {
      if (!clips.length) {
        setMsg(t("No captions on the timeline"));
        return;
      }
      const content = srtSerialize(
        clips.map((c) => ({ startMs: c.startMs, endMs: c.endMs, text: c.clip.text!.text })),
      );
      const saved = await invoke<string | null>("recorder_project_srt_save", {
        suggestedName: "captions.srt",
        content,
      });
      if (saved) setMsg(t("Exported {count} captions", { count: clips.length }));
    } catch (e) {
      setMsg(t("Couldn't export captions") + `: ${String(e)}`);
    } finally {
      setWorking(false);
    }
  };

  return (
    <div className="cx-media-body cx-captions">
      <div className="cx-captions-head">
        <div className="cx-captions-count">
          {t("{count} captions", { count: clips.length })}
        </div>
        {styleNames.length > 0 && (
          <select
            className="cx-field cx-select cx-caption-style"
            value={style}
            onChange={(e) => setStyle(e.target.value)}
            aria-label={t("Caption style")}
            title={t("Caption style")}
          >
            <option value="">{t("Default style")}</option>
            {styleNames.map((n) => (
              <option key={n} value={n}>{n}</option>
            ))}
          </select>
        )}
        <div className="cx-captions-actions">
          {projectId && (
            <button type="button" className="cx-btn" onClick={() => void importTranscript()} disabled={disabled}>
              {t("From transcript")}
            </button>
          )}
          <button type="button" className="cx-btn" onClick={() => void importSrt()} disabled={disabled}>
            <Icon icon={Upload01Icon} size={14} />
            {t("Import SRT")}
          </button>
          <button type="button" className="cx-btn" onClick={() => void exportSrt()} disabled={disabled || clips.length === 0}>
            <Icon icon={Download01Icon} size={14} />
            {t("Export SRT")}
          </button>
        </div>
      </div>
      {msg && <div className="cx-note">{msg}</div>}
      <div className="cx-media-empty">
        {t("Captions are text clips on a caption lane. Import an .srt file or export the timeline's text clips.")}
      </div>
      {clips.length > 0 && (
        <div className="cx-captions-list">
          {clips.slice(0, 50).map((c, i) => (
            <div key={c.clip.id + i} className="cx-caption-row">
              <span className="cx-caption-time">
                {srtTimestamp(c.startMs)} → {srtTimestamp(c.endMs)}
              </span>
              <span className="cx-caption-text">{c.clip.text!.text.replace(/\n/g, " ")}</span>
            </div>
          ))}
          {clips.length > 50 && (
            <div className="cx-note">{t("…and {count} more", { count: clips.length - 50 })}</div>
          )}
        </div>
      )}
    </div>
  );
}
