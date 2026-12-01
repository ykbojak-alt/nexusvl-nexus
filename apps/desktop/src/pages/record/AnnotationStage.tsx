import type { Annotation } from "@/lib/types";
import { AnnotationTimeline } from "./AnnotationTimeline";

/// The annotated preview: a dark video stage with the picked annotation's text/box rendered in
/// place (the stage is a fraction of the source frame's size, so annotation coords are scaled to
/// a nominal 1920×1080 capture), with the timeline below it.
const FRAME_W = 1920;
const FRAME_H = 1080;

export function AnnotationStage({
  annotations,
  selectedId,
  durationMs,
  playheadMs,
  onSelect,
  onSeek,
}: {
  annotations: Annotation[];
  selectedId: string | null;
  durationMs: number;
  playheadMs: number;
  onSelect: (id: string) => void;
  onSeek: (ms: number) => void;
}) {
  const active = annotations.filter((a) => a.startMs <= playheadMs && (a.endMs == null || a.endMs >= playheadMs));
  const shown = active.length ? active : annotations.filter((a) => a.id === selectedId);

  const pct = (v: number, base: number) => `${(v / base) * 100}%`;

  return (
    <div className="cp-rec-stage">
      <div className="frame">
        {shown.map((a) =>
          a.kind === "box" ? (
            <div
              key={a.id}
              className="cp-rec-tag box"
              style={{
                left: pct(a.x, FRAME_W),
                top: pct(a.y, FRAME_H),
                width: pct(a.w, FRAME_W),
                height: pct(a.h, FRAME_H),
                borderColor: a.color,
                background: a.filled ? withAlpha(a.color, 0.16) : "transparent",
                outline: a.id === selectedId ? "1px solid rgba(255,255,255,.7)" : undefined,
              }}
            />
          ) : (
            <div
              key={a.id}
              className="cp-rec-tag text"
              style={{
                left: pct(a.x, FRAME_W),
                top: pct(a.y, FRAME_H),
                // size is in source pixels; scale to the stage (stage is much smaller than the frame)
                fontSize: `clamp(10px, ${(a.size / FRAME_H) * 100}cqh, 40px)`,
                color: a.color,
                outline: a.id === selectedId ? "1px solid rgba(255,255,255,.7)" : undefined,
              }}
            >
              {a.text}
            </div>
          ),
        )}
      </div>
      <AnnotationTimeline
        annotations={annotations}
        durationMs={durationMs}
        selectedId={selectedId}
        playheadMs={playheadMs}
        onSelect={onSelect}
        onSeek={onSeek}
      />
    </div>
  );
}

function withAlpha(hex: string, alpha: number): string {
  const m = hex.replace("#", "");
  if (m.length !== 6) return `rgba(255, 212, 0, ${alpha})`;
  const r = parseInt(m.slice(0, 2), 16);
  const g = parseInt(m.slice(2, 4), 16);
  const b = parseInt(m.slice(4, 6), 16);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}
