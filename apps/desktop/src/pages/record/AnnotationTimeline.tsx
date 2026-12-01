import { t } from "@/i18n";
import { clock } from "@/lib/format";
import type { Annotation } from "@/lib/types";

/// Timeline under the preview: a ruler, one track per kind (Text / Box), clips positioned by
/// startMs..endMs over the total duration, and a red playhead. Clicking a clip selects it;
/// clicking empty track space seeks. When endMs is null the clip runs to the end.
export function AnnotationTimeline({
  annotations,
  durationMs,
  selectedId,
  playheadMs,
  onSelect,
  onSeek,
}: {
  annotations: Annotation[];
  durationMs: number;
  selectedId: string | null;
  playheadMs: number;
  onSelect: (id: string) => void;
  onSeek: (ms: number) => void;
}) {
  const total = Math.max(1, durationMs);
  const ticks = 5;
  const ruler = Array.from({ length: ticks }, (_, i) => clock((total / 1000) * (i / (ticks - 1))));

  const span = (a: Annotation) => {
    const s = Math.max(0, Math.min(a.startMs, total));
    const e = Math.max(s, Math.min(a.endMs ?? total, total));
    const left = (s / total) * 100;
    const width = Math.max(1.5, ((e - s) / total) * 100);
    return { left, width };
  };

  const track = (kind: "text" | "box", label: string) => (
    <div className="line">
      <span className="tlabel">{label}</span>
      <div
        className="track"
        onPointerDown={(e) => {
          const b = e.currentTarget.getBoundingClientRect();
          onSeek(Math.round(((e.clientX - b.left) / b.width) * total));
        }}
      >
        {annotations
          .filter((a) => a.kind === kind)
          .map((a) => {
            const { left, width } = span(a);
            const text = a.kind === "text" ? a.text : t("Highlight");
            return (
              <div
                key={a.id}
                className="cp-rec-clip"
                data-kind={a.kind}
                data-selected={a.id === selectedId || undefined}
                style={{ left: `${left}%`, width: `${width}%` }}
                onPointerDown={(e) => {
                  e.stopPropagation();
                  onSelect(a.id);
                }}
              >
                {text}
              </div>
            );
          })}
      </div>
    </div>
  );

  return (
    <div className="cp-rec-tl">
      <div className="ruler">
        {ruler.map((r, i) => (
          <span key={i}>{r}</span>
        ))}
      </div>
      {annotations.length === 0 ? (
        <div className="empty">{t("No annotations yet")}</div>
      ) : (
        <>
          {track("text", t("Text"))}
          {track("box", t("Box"))}
          <div className="line" style={{ height: 0 }}>
            <span className="tlabel" />
            <div className="track" style={{ height: 0, background: "none", boxShadow: "none" }}>
              <div className="cp-rec-playhead" style={{ left: `${(Math.min(playheadMs, total) / total) * 100}%` }} />
            </div>
          </div>
        </>
      )}
    </div>
  );
}
