import { t } from "@/i18n";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { BlendMode, ClipRect, TrackClip } from "../tracks";
import { TRANSITION_KINDS, type ClipTransition, type TransitionKind } from "../tracks";
import { transitionKindLabel } from "../TracksPanel";
import { Note, Param, Section, SelectField, SwitchRow, Subhead } from "./controls";
import { KeyframesPanel } from "./KeyframesPanel";

// W-073 P3b: Concat clip inspector (spec 03-inspector.md). Edits the fields
// the engine already consumes: transform/crop pixel rects (document.rs →
// export/layers.rs), speed, volume/mute, fades, opacity. `null` transform =
// engine default (fit canvas); `null` crop = full source frame.

type Patch = Partial<TrackClip>;

export function ClipInspector({
  clip,
  canvasW,
  canvasH,
  projectId,
  onPatch,
  tab = "all",
}: {
  clip: TrackClip;
  canvasW: number;
  canvasH: number;
  projectId: string;
  onPatch: (patch: Patch) => void;
  /** Concat tab strip: "video" | "audio" | "all" (text clips use "all"). */
  tab?: "video" | "audio" | "all";
}) {
  const isMedia = clip.source.file !== "";
  const isText = clip.text != null;
  const showVideo = tab !== "audio" && isMedia;
  const showAudio = tab !== "video" && !isText && isMedia;

  // Source dims for crop bounds — probed lazily once the clip has a crop.
  const [srcDims, setSrcDims] = useState<{ w: number; h: number } | null>(null);
  useEffect(() => {
    if (!clip.crop || srcDims || !projectId || !clip.source.file) return;
    let alive = true;
    invoke<{ width: number; height: number }>("recorder_project_media_probe", {
      projectId,
      relPath: clip.source.file,
    })
      .then((r) => {
        if (alive && r.width > 0 && r.height > 0) setSrcDims({ w: r.width, h: r.height });
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [clip.crop, srcDims, projectId, clip.source.file]);

  const setAxis = (field: "transform" | "crop", axis: keyof ClipRect, v: number) => {
    const cur = clip[field];
    if (!cur) return;
    onPatch({ [field]: { ...cur, [axis]: Math.round(v) } });
  };

  const cropMax = srcDims ?? { w: 16384, h: 16384 };

  // W-073 P3: blend modes the engine understands (DEVIN f616af1 —
  // TrackClip.blend → blend filter chain; clip overrides the lane value,
  // unset = lane blend wins).
  const blendOptions: { value: string; label: string }[] = [
    { value: "normal", label: t("Normal") },
    { value: "multiply", label: t("Multiply") },
    { value: "screen", label: t("Screen") },
    { value: "add", label: t("Additive") },
    { value: "lighten", label: t("Lighten") },
    { value: "darken", label: t("Darken") },
  ];
  const blendValue = clip.blend ?? "normal";
  // An unknown blend from an older doc stays visible instead of silently
  // snapping the select back to "normal".
  const blendSelect =
    blendOptions.some((o) => o.value === blendValue)
      ? blendOptions
      : [...blendOptions, { value: blendValue, label: blendValue }];
  const blendSummary = blendSelect.find((o) => o.value === blendValue)?.label ?? blendValue;

  return (
    <>
      {showVideo && (
        <>
          <Section
            title={t("Transform")}
            summary={clip.transform ? `${clip.transform.w}×${clip.transform.h}` : t("Fit")}
          >
            <SwitchRow
              label={t("Custom transform")}
              checked={clip.transform != null}
              onChange={(on) =>
                onPatch({
                  transform: on ? { x: 0, y: 0, w: canvasW || 1920, h: canvasH || 1080 } : null,
                })
              }
            />
            {clip.transform && (
              <>
                <Param label={t("X")} value={clip.transform.x} min={-8192} max={8192} step={1} onCommit={(v) => setAxis("transform", "x", v)} />
                <Param label={t("Y")} value={clip.transform.y} min={-8192} max={8192} step={1} onCommit={(v) => setAxis("transform", "y", v)} />
                <Param label={t("Width")} value={clip.transform.w} min={2} max={7680} step={1} onCommit={(v) => setAxis("transform", "w", v)} />
                <Param label={t("Height")} value={clip.transform.h} min={2} max={4320} step={1} onCommit={(v) => setAxis("transform", "h", v)} />
                <Note>{t("Content is fitted inside the box, centred.")}</Note>
              </>
            )}
          </Section>

          <Section
            title={t("Crop")}
            summary={clip.crop ? `${clip.crop.w}×${clip.crop.h}` : t("Full frame")}
          >
            <SwitchRow
              label={t("Crop clip")}
              checked={clip.crop != null}
              onChange={(on) => {
                if (!on) return onPatch({ crop: null });
                // Defaults to the probed source frame; until the probe lands
                // the rect uses a 1080p guess — the engine ignores w/h<=0.
                onPatch({
                  crop: { x: 0, y: 0, w: srcDims?.w ?? 1920, h: srcDims?.h ?? 1080 },
                });
              }}
            />
            {clip.crop && (
              <>
                <Param label={t("Left")} value={clip.crop.x} min={0} max={cropMax.w} step={1} onCommit={(v) => setAxis("crop", "x", v)} />
                <Param label={t("Top")} value={clip.crop.y} min={0} max={cropMax.h} step={1} onCommit={(v) => setAxis("crop", "y", v)} />
                <Param label={t("Width")} value={clip.crop.w} min={2} max={cropMax.w} step={1} onCommit={(v) => setAxis("crop", "w", v)} />
                <Param label={t("Height")} value={clip.crop.h} min={2} max={cropMax.h} step={1} onCommit={(v) => setAxis("crop", "h", v)} />
                <Note>{t("Crop is in source pixels.")}</Note>
              </>
            )}
          </Section>

          <Section title={t("Speed")} summary={`×${clip.speed.toFixed(2)}`}>
            <Param
              label={t("Speed")}
              value={clip.speed}
              min={1 / 16}
              max={16}
              step={0.05}
              format="ratio"
              onCommit={(v) => onPatch({ speed: Math.round(v * 100) / 100 })}
            />
            <Note>{t("Output length changes; the source span stays fixed.")}</Note>
          </Section>

          <Section
            title={t("Opacity")}
            summary={`${Math.round((clip.opacity ?? 1) * 100)}%`}
          >
            <Param
              label={t("Opacity")}
              value={clip.opacity ?? 1}
              min={0}
              max={1}
              step={0.01}
              format="percent"
              defaultValue={1}
              onCommit={(v) => onPatch({ opacity: v >= 1 ? null : v })}
            />
          </Section>

          {/* W-073 P3: blend + flips. Engine contract (DEVIN f616af1):
              flipH/flipV → ffmpeg hflip/vflip, blend → split/crop/blend/
              overlay chain. Purely a clip-level override — the lane blend
              applies while this is "normal". */}
          <Section title={t("Blend")} summary={blendSummary}>
            <SelectField
              value={blendValue}
              options={blendSelect}
              onChange={(v) =>
                onPatch({ blend: v === "normal" ? undefined : (v as BlendMode) })
              }
            />
            <SwitchRow
              label={t("Flip horizontal")}
              checked={clip.flipH === true}
              onChange={(v) => onPatch({ flipH: v })}
            />
            <SwitchRow
              label={t("Flip vertical")}
              checked={clip.flipV === true}
              onChange={(v) => onPatch({ flipV: v })}
            />
            <Note>{t("Blend and flips are applied on export.")}</Note>
          </Section>

          <Section
            title={t("Transition")}
            summary={
              clip.transitionIn || clip.transitionOut
                ? `${clip.transitionIn ? transitionKindLabel(clip.transitionIn.kind) : "—"} · ${clip.transitionOut ? transitionKindLabel(clip.transitionOut.kind) : "—"}`
                : t("None")
            }
          >
            {(["in", "out"] as const).map((edge) => {
              const tr = edge === "in" ? clip.transitionIn : clip.transitionOut;
              const field = edge === "in" ? "transitionIn" : "transitionOut";
              return (
                <div key={edge} className="cx-transition-row">
                  <Subhead>{edge === "in" ? t("Transition in") : t("Transition out")}</Subhead>
                  <SelectField
                    value={tr?.kind ?? "none"}
                    options={[
                      { value: "none", label: t("None") },
                      ...TRANSITION_KINDS.map((k) => ({ value: k.value, label: transitionKindLabel(k.value) })),
                    ]}
                    onChange={(v) => {
                      if (v === "none") onPatch({ [field]: null });
                      else {
                        const kind = v as TransitionKind;
                        onPatch({
                          [field]: { kind, durationMs: tr?.durationMs ?? 500 } satisfies ClipTransition,
                        });
                      }
                    }}
                  />
                  {tr && (
                    <Param
                      label={t("Duration")}
                      value={tr.durationMs}
                      min={50}
                      max={10000}
                      step={50}
                      format="plain"
                      unit="ms"
                      onCommit={(v) => onPatch({ [field]: { ...tr, durationMs: Math.round(v) } })}
                    />
                  )}
                </div>
              );
            })}
            <Note>{t("Transitions apply at the clip's edges.")}</Note>
          </Section>
        </>
      )}

      {showAudio && (
        <Section
          title={t("Audio")}
          summary={
            clip.muted
              ? t("Muted")
              : clip.gainDb != null
                ? `${clip.gainDb > 0 ? "+" : ""}${clip.gainDb} dB`
                : clip.volume != null
                  ? `${Math.round((clip.volume ?? 1) * 100)}%`
                  : t("Unity")
          }
        >
          <SwitchRow label={t("Mute")} checked={clip.muted} onChange={(v) => onPatch({ muted: v })} />
          <Param
            label={t("Volume")}
            value={clip.volume ?? 1}
            min={0}
            max={2}
            step={0.05}
            format="percent"
            disabled={clip.muted}
            defaultValue={1}
            onCommit={(v) => {
              const g = Math.round(v * 100) / 100;
              onPatch({ volume: g === 1 ? null : g, gainDb: null });
            }}
          />
          <Param
            label={t("Gain")}
            value={clip.gainDb ?? 0}
            min={-60}
            max={24}
            step={0.5}
            format="db"
            disabled={clip.muted}
            defaultValue={0}
            onCommit={(v) => {
              const g = Math.round(v * 2) / 2;
              onPatch({ gainDb: g === 0 ? null : g, volume: null });
            }}
          />
          <Param label={t("Fade in")} value={clip.fadeInMs} min={0} max={60000} step={50} format="plain" unit="ms" onCommit={(v) => onPatch({ fadeInMs: Math.round(v) })} />
          <Param label={t("Fade out")} value={clip.fadeOutMs} min={0} max={60000} step={50} format="plain" unit="ms" onCommit={(v) => onPatch({ fadeOutMs: Math.round(v) })} />
        </Section>
      )}

      {/* W-074 P11: content-axis keyframe tracks (engine `keyframes`). The panel
          filters params by tab — opacity on video, volume/gainDb on audio. */}
      {isMedia && <KeyframesPanel clip={clip} tab={tab} onPatch={onPatch} />}
    </>
  );
}
