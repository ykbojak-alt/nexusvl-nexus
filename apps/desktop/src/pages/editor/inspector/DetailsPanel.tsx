import { t } from "@/i18n";
import type { TrackLayer } from "../tracks";
import { Section } from "./controls";

// W-073 P3c: Concat "Details" panel (spec 03-inspector.md §2) — read-only
// project facts shown when nothing is selected: FactRow = muted label left,
// selectable value right.

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="cx-fact">
      <span className="cx-fact-label">{label}</span>
      <input className="cx-field cx-fact-value" readOnly value={value} onFocus={(e) => e.currentTarget.select()} />
    </div>
  );
}

function fmtDur(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  return h > 0
    ? `${h}:${String(m).padStart(2, "0")}:${String(sec).padStart(2, "0")}`
    : `${m}:${String(sec).padStart(2, "0")}`;
}

export function DetailsPanel({
  title,
  width,
  height,
  fps,
  durationMs,
  layers,
}: {
  title: string;
  width: number;
  height: number;
  fps: number;
  durationMs: number;
  layers: TrackLayer[];
}) {
  const clips = layers.reduce((n, l) => n + l.clips.length, 0);
  const media = layers.filter((l) => l.clips.length > 0).length;
  return (
    <>
      <Section title={t("Project")} defaultOpen>
        <Fact label={t("Name")} value={title} />
        <Fact label={t("Resolution")} value={`${width}×${height}`} />
        <Fact label={t("Frame rate")} value={`${fps} fps`} />
        <Fact label={t("Duration")} value={fmtDur(durationMs)} />
      </Section>
      <Section title={t("Contents")} defaultOpen>
        <Fact label={t("Tracks")} value={String(layers.length)} />
        <Fact label={t("With clips")} value={String(media)} />
        <Fact label={t("Clips")} value={String(clips)} />
      </Section>
    </>
  );
}
