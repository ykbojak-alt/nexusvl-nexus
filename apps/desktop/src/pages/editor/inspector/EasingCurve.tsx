import { t } from "@/i18n";
import { useCallback, useMemo, useRef } from "react";
import { sampleTrack } from "../keyframes";
import {
  bezierProgress,
  clamp01,
  curvePath,
  pointsOf,
  type BezierPoints,
} from "./easingModel";
import "./easing-curve.css";

// W-074 P16: cubic-bézier easing editor for one keyframe key. Pure geometry
// (clamp, curve via the engine solver, wire shape) lives in easingModel.ts so
// the test runs it under `node`; this file is the React shell + drag handling.
// The curve is drawn with keyframes.ts `sampleTrack` — the same solver export
// uses — passed explicitly into the pure model.

export type { BezierPoints } from "./easingModel";
export { pointsOf } from "./easingModel";

const HANDLES = ["P1", "P2"] as const;
type HandleName = (typeof HANDLES)[number];

export function EasingCurve({
  points,
  onChange,
  size = 160,
}: {
  points: BezierPoints;
  onChange: (next: BezierPoints) => void;
  size?: number;
}) {
  const svgRef = useRef<SVGSVGElement | null>(null);
  const drag = useRef<HandleName | null>(null);

  const path = useMemo(() => curvePath(points, size, sampleTrack), [points, size]);

  // Client px → normalized (0..1, y flipped) point on the square.
  const toUnit = useCallback((clientX: number, clientY: number): { x: number; y: number } => {
    const el = svgRef.current;
    if (!el) return { x: 0, y: 0 };
    const r = el.getBoundingClientRect();
    return {
      x: clamp01((clientX - r.left) / r.width),
      y: clamp01(1 - (clientY - r.top) / r.height),
    };
  }, []);

  const beginDrag = (h: HandleName) => (e: React.PointerEvent) => {
    e.preventDefault();
    drag.current = h;
    const move = (ev: PointerEvent) => {
      if (!drag.current) return;
      const { x, y } = toUnit(ev.clientX, ev.clientY);
      const next: BezierPoints = { ...points };
      if (drag.current === "P1") {
        next.x1 = x;
        next.y1 = y;
      } else {
        next.x2 = x;
        next.y2 = y;
      }
      onChange(next);
    };
    const up = () => {
      drag.current = null;
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  const px = (v: number) => v * size;
  const py = (v: number) => (1 - v) * size;
  const s = size;

  return (
    <div className="cx-easing">
      <svg
        ref={svgRef}
        className="cx-easing-svg"
        viewBox={`0 0 ${s} ${s}`}
        width={s}
        height={s}
        role="img"
        aria-label={t("Easing curve")}
      >
        <rect x={0} y={0} width={s} height={s} className="cx-easing-frame" />
        <line x1={0} y1={s} x2={s} y2={0} className="cx-easing-diag" />
        <line x1={0} y1={s} x2={px(points.x1)} y2={py(points.y1)} className="cx-easing-handle-line" />
        <line x1={s} y1={0} x2={px(points.x2)} y2={py(points.y2)} className="cx-easing-handle-line" />
        <polyline points={path} className="cx-easing-curve" />
        {HANDLES.map((h) => {
          const cx = h === "P1" ? px(points.x1) : px(points.x2);
          const cy = h === "P1" ? py(points.y1) : py(points.y2);
          return (
            <circle
              key={h}
              cx={cx}
              cy={cy}
              r={7}
              className={`cx-easing-handle cx-easing-${h.toLowerCase()}`}
              onPointerDown={beginDrag(h)}
            />
          );
        })}
      </svg>
      <div className="cx-easing-readout">
        <span>
          P1 <b>{points.x1.toFixed(2)}</b>, <b>{points.y1.toFixed(2)}</b>
        </span>
        <span>
          P2 <b>{points.x2.toFixed(2)}</b>, <b>{points.y2.toFixed(2)}</b>
        </span>
      </div>
    </div>
  );
}
