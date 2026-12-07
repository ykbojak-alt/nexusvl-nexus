import { t, type Key } from "@/i18n";
import { useMemo } from "react";
import type { ClipKey, ClipKeyframeTrack, TrackClip } from "../tracks";
import {
  contentTickAt,
  outMsAtContentTick,
  ticksToMs,
  TICKS_PER_MS,
  type KeyEasing,
} from "../keyframes";
import { Note, Param, Section, SelectField, Subhead, type ParamFormat } from "./controls";
import { EasingCurve, pointsOf } from "./EasingCurve";

// W-074 P11: keyframe panel for a clip. Edits `TrackClip.keyframes` — the
// engine's content-axis tracks (crates/nexusvl-editor-engine/src/keyframes.rs,
// export/kf.rs). The KEY `at` is ABSOLUTE source-media ticks (Rust ClipKey),
// matching what the engine samples; the UI shows/edits output-timeline ms and
// converts through the SPARK bridge (../keyframes.ts) — the exact port of
// document.rs `src_ms_at_out_ms`.
//
// Only params the export actually renders (kf.rs RENDERED_PARAMS) are offered:
// opacity (video alpha), volume / gainDb (audio gain). Other params would
// export-warn and render static, so the panel does not pretend they animate.

type ParamId = "opacity" | "volume" | "gainDb";

const PARAMS: {
  id: ParamId;
  label: Key;
  min: number;
  max: number;
  step: number;
  format: ParamFormat;
  unit?: string;
}[] = [
  { id: "opacity", label: "Opacity", min: 0, max: 1, step: 0.01, format: "percent" },
  { id: "volume", label: "Volume", min: 0, max: 2, step: 0.05, format: "percent" },
  { id: "gainDb", label: "Gain", min: -60, max: 24, step: 0.5, format: "db" },
];

type EasingKind = "linear" | "ease-in" | "ease-out";

const EASING_PRESETS: Record<
  EasingKind,
  { x1: number; y1: number; x2: number; y2: number }
> = {
  linear: { x1: 0, y1: 0, x2: 1, y2: 1 },
  "ease-in": { x1: 0.42, y1: 0, x2: 1, y2: 1 },
  "ease-out": { x1: 0, y1: 0, x2: 0.58, y2: 1 },
};

/** Default value a fresh key takes — the clip's current static field, else the
 *  param's neutral value (opacity 1, volume 1, gain 0). */
function currentValue(clip: TrackClip, id: string): number {
  switch (id) {
    case "opacity":
      return clip.opacity ?? 1;
    case "volume":
      return clip.volume ?? 1;
    case "gainDb":
      return clip.gainDb ?? 0;
    default:
      return 0;
  }
}

/** Easing → a compact select value; a non-preset bezier reads as "custom". */
function easingKind(e: KeyEasing | undefined): EasingKind | "custom" {
  if (!e || e.type === "linear") return "linear";
  if (e.type === "bezier") {
    for (const kind of ["ease-in", "ease-out"] as const) {
      const p = EASING_PRESETS[kind];
      if (p.x1 === e.x1 && p.y1 === e.y1 && p.x2 === e.x2 && p.y2 === e.y2) return kind;
    }
  }
  return "custom";
}

function easeToEasing(kind: EasingKind): KeyEasing {
  return kind === "linear" ? { type: "linear" } : { type: "bezier", ...EASING_PRESETS[kind] };
}

function paramMeta(id: string): {
  min: number;
  max: number;
  step: number;
  format: ParamFormat;
  unit?: string;
} {
  return PARAMS.find((p) => p.id === id) ?? { min: 0, max: 2, step: 0.01, format: "plain" };
}

function paramLabel(id: string): Key {
  return PARAMS.find((p) => p.id === id)?.label ?? (id as Key);
}

export function KeyframesPanel({
  clip,
  tab = "all",
  onPatch,
  selectedKey,
  onSelectKey,
}: {
  clip: TrackClip;
  /** Concat tab: opacity belongs to video, volume/gainDb to audio. */
  tab?: "video" | "audio" | "all";
  onPatch: (patch: Partial<TrackClip>) => void;
  /* W-075 P2: selection sync with the dopesheet (both optional). */
  /** The key currently selected elsewhere (dopesheet) → highlight its row. */
  selectedKey?: { param: string; at: number } | null;
  /** Selecting a key here raises it so the dopesheet highlights the same key. */
  onSelectKey?: (key: { param: string; at: number }) => void;
}) {
  const tracks = clip.keyframes ?? [];

  const allowed = PARAMS.filter((p) =>
    tab === "all" ? true : tab === "video" ? p.id === "opacity" : p.id !== "opacity",
  );
  const present = new Set(tracks.map((tr) => tr.param));
  const addable = allowed.filter((p) => !present.has(p.id));
  const totalKeys = tracks.reduce((n, tr) => n + (tr.keys?.length ?? 0), 0);

  const setTrack = (param: string, keys: ClipKey[]) => {
    const rest = tracks.filter((tr) => tr.param !== param);
    const next: ClipKeyframeTrack[] = keys.length ? [...rest, { param, keys }] : rest;
    onPatch({ keyframes: next.length ? next : undefined });
  };

  const addTrack = (param: string) => {
    // One key at the clip's src-in (content tick of output start) holding the
    // current static value — a valid single-key "hold" the engine renders.
    const at = contentTickAt(clip, clip.timelineStartMs);
    setTrack(param, [{ at, value: currentValue(clip, param), easing: { type: "linear" } }]);
  };

  return (
    <Section
      title={t("Keyframes")}
      summary={totalKeys === 0 ? t("None") : t("{n} keys", { n: totalKeys })}
      defaultOpen={totalKeys > 0}
    >
      {addable.length > 0 && (
        <div className="cx-kf-addrow">
          {addable.map((p) => (
            <button
              key={p.id}
              type="button"
              className="cx-field cx-kf-addbtn"
              onClick={() => addTrack(p.id)}
            >
              + {t(p.label)}
            </button>
          ))}
        </div>
      )}
      {tracks.length === 0 && (
        <Note>{t("No keyframes yet — add a track to animate a property.")}</Note>
      )}
      {tracks.map((tr) => (
        <KeyframeTrackRow
          key={tr.param}
          param={tr.param}
          keys={tr.keys ?? []}
          clip={clip}
          onChange={(keys) => setTrack(tr.param, keys)}
          selectedAt={selectedKey?.param === tr.param ? selectedKey.at : null}
          onSelectKey={onSelectKey ? (at) => onSelectKey({ param: tr.param, at }) : undefined}
        />
      ))}
      <Note>{t("Keyframes are sampled on the source timeline and rendered on export.")}</Note>
    </Section>
  );
}

function KeyframeTrackRow({
  param,
  keys,
  clip,
  onChange,
  selectedAt,
  onSelectKey,
}: {
  param: string;
  keys: ClipKey[];
  clip: TrackClip;
  onChange: (keys: ClipKey[]) => void;
  /** Tick of the selected key on THIS track (highlight), or null. */
  selectedAt?: number | null;
  /** Called when a key row is clicked (raises selection to the dopesheet). */
  onSelectKey?: (at: number) => void;
}) {
  const meta = paramMeta(param);
  const sorted = useMemo(() => [...keys].sort((a, b) => a.at - b.at), [keys]);

  // Output-timeline span the clip occupies (ms) — bounds for the time field.
  const outEnd = clip.timelineStartMs + Math.max(0, clip.srcOutMs - clip.srcInMs) / Math.max(clip.speed, 1e-6);

  const setKey = (i: number, patch: Partial<ClipKey>) => {
    onChange(sorted.map((k, idx) => (idx === i ? { ...k, ...patch } : k)));
  };

  const addKey = () => {
    // Append one key half a second past the last (clamped to the clip span by
    // contentTickAt); hold the previous value so the curve stays continuous.
    const lastAt = sorted.length
      ? sorted[sorted.length - 1].at
      : contentTickAt(clip, clip.timelineStartMs);
    const lastMs = ticksToMs(lastAt);
    const at = contentTickAt(clip, Math.min(outEnd, lastMs + 500));
    const value = sorted.length ? sorted[sorted.length - 1].value : currentValue(clip, param);
    onChange([...sorted, { at: at <= lastAt ? lastAt + TICKS_PER_MS : at, value, easing: { type: "linear" } }]);
  };

  const removeKey = (i: number) => onChange(sorted.filter((_, idx) => idx !== i));

  return (
    <div className="cx-kf-track">
      <Subhead>{t(paramLabel(param))}</Subhead>
      <div className="cx-kf-keys">
        {sorted.map((k, i) => (
          <div
            key={i}
            className={`cx-kf-key${selectedAt != null && selectedAt === k.at ? " is-selected" : ""}`}
            onPointerDownCapture={() => onSelectKey?.(k.at)}
          >
            <Param
              label={t("Time")}
              value={Math.round(outMsAtContentTick(clip, k.at))}
              min={clip.timelineStartMs}
              max={outEnd}
              step={1}
              format="plain"
              unit="ms"
              onCommit={(v) => setKey(i, { at: contentTickAt(clip, v) })}
            />
            <Param
              label={t("Value")}
              value={k.value}
              min={meta.min}
              max={meta.max}
              step={meta.step}
              format={meta.format}
              unit={meta.unit}
              onCommit={(v) => setKey(i, { value: v })}
            />
            <SelectField
              value={easingKind(k.easing)}
              options={[
                { value: "linear", label: t("Linear") },
                { value: "ease-in", label: t("Ease in") },
                { value: "ease-out", label: t("Ease out") },
                { value: "custom", label: t("Custom") },
              ]}
              onChange={(v) => {
                if (v === "custom") {
                  // Picking Custom keeps an existing bezier; a linear/preset key
                  // seeds an ease-in-out curve so the editor has something to grab.
                  if (easingKind(k.easing) !== "custom")
                    setKey(i, { easing: { type: "bezier", x1: 0.42, y1: 0, x2: 0.58, y2: 1 } });
                  return;
                }
                setKey(i, { easing: easeToEasing(v as EasingKind) });
              }}
            />
            <button
              type="button"
              className="cx-param-reset cx-kf-del"
              title={t("Remove key")}
              aria-label={t("Remove key")}
              onClick={() => removeKey(i)}
            >
              ×
            </button>
            {/* W-074 P16: the curve editor shows for any real bezier (presets are
                beziers too) and not for a plain linear key. Dragging a handle
                writes a custom bezier through the same `onPatch` key-edit path. */}
            {easingKind(k.easing) !== "linear" && pointsOf(k.easing) && (
              <EasingCurve
                points={pointsOf(k.easing)!}
                onChange={(p) => setKey(i, { easing: { type: "bezier", ...p } })}
              />
            )}
          </div>
        ))}
      </div>
      <div className="cx-kf-foot">
        <button type="button" className="cx-field cx-kf-addkey" onClick={addKey}>
          + {t("Add key")}
        </button>
        <button
          type="button"
          className="cx-param-reset cx-kf-del-track"
          title={t("Remove track")}
          onClick={() => onChange([])}
        >
          {t("Remove track")}
        </button>
      </div>
    </div>
  );
}
