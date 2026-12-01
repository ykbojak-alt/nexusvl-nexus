import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button } from "@/components/ui/button";
import type { Rect } from "../record/types";

const MIN = 40;

type Drag =
  | { mode: "new"; sx: number; sy: number }
  | { mode: "move"; sx: number; sy: number; o: Rect }
  | { mode: "resize"; sx: number; sy: number; o: Rect; corner: "nw" | "ne" | "sw" | "se" };

/// Full-window overlay to draw the capture area. Drag on empty space to make a fresh
/// selection, drag inside to move it, grab a corner to resize. Esc cancels, Enter confirms.
/// Returns a Rect in window pixels (the page passes it into RecordingSpec.area).
export function AreaPicker({ initial, onCancel, onConfirm }: { initial: Rect | null; onCancel: () => void; onConfirm: (r: Rect) => void }) {
  const [sel, setSel] = useState<Rect | null>(initial);
  const drag = useRef<Drag | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);

  const rectOf = (e: PointerEvent | React.PointerEvent): { x: number; y: number } => {
    const b = rootRef.current?.getBoundingClientRect();
    return { x: e.clientX - (b?.left ?? 0), y: e.clientY - (b?.top ?? 0) };
  };

  const clamp = useCallback((r: Rect): Rect => {
    const b = rootRef.current?.getBoundingClientRect();
    const W = b?.width ?? 0;
    const H = b?.height ?? 0;
    let { x, y, w, h } = r;
    w = Math.max(MIN, w);
    h = Math.max(MIN, h);
    x = Math.max(0, Math.min(x, W - w));
    y = Math.max(0, Math.min(y, H - h));
    return { x, y, w, h };
  }, []);

  const onDown = (e: React.PointerEvent, mode: "new" | "move" | "resize", corner?: "nw" | "ne" | "sw" | "se") => {
    e.preventDefault();
    e.stopPropagation();
    (e.target as HTMLElement).setPointerCapture?.(e.pointerId);
    const p = rectOf(e);
    if (mode === "new") drag.current = { mode: "new", sx: p.x, sy: p.y };
    else if (mode === "move" && sel) drag.current = { mode: "move", sx: p.x, sy: p.y, o: sel };
    else if (mode === "resize" && sel && corner) drag.current = { mode: "resize", sx: p.x, sy: p.y, o: sel, corner };
  };

  useEffect(() => {
    const move = (e: PointerEvent) => {
      const d = drag.current;
      if (!d) return;
      const p = rectOf(e);
      if (d.mode === "new") {
        setSel(
          clamp({
            x: Math.min(d.sx, p.x),
            y: Math.min(d.sy, p.y),
            w: Math.abs(p.x - d.sx),
            h: Math.abs(p.y - d.sy),
          }),
        );
      } else if (d.mode === "move") {
        setSel(clamp({ x: d.o.x + (p.x - d.sx), y: d.o.y + (p.y - d.sy), w: d.o.w, h: d.o.h }));
      } else {
        const o = d.o;
        let x = o.x,
          y = o.y,
          w = o.w,
          h = o.h;
        if (d.corner === "nw") {
          x = Math.min(o.x + p.x - d.sx, o.x + o.w - MIN);
          y = Math.min(o.y + p.y - d.sy, o.y + o.h - MIN);
          w = o.x + o.w - x;
          h = o.y + o.h - y;
        } else if (d.corner === "ne") {
          y = Math.min(o.y + p.y - d.sy, o.y + o.h - MIN);
          h = o.y + o.h - y;
          w = Math.max(MIN, o.w + (p.x - d.sx));
        } else if (d.corner === "sw") {
          x = Math.min(o.x + p.x - d.sx, o.x + o.w - MIN);
          w = o.x + o.w - x;
          h = Math.max(MIN, o.h + (p.y - d.sy));
        } else {
          w = Math.max(MIN, o.w + (p.x - d.sx));
          h = Math.max(MIN, o.h + (p.y - d.sy));
        }
        setSel(clamp({ x, y, w, h }));
      }
    };
    const up = () => {
      drag.current = null;
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") onCancel();
      else if (e.key === "Enter" && sel) onConfirm(sel);
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
    addEventListener("keydown", key);
    return () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      removeEventListener("keydown", key);
    };
  }, [clamp, onCancel, onConfirm, sel]);

  return (
    <div className="cp-rec-area" ref={rootRef} onPointerDown={(e) => onDown(e, "new")} role="presentation">
      <div className="desk" />
      {sel && (
        <div
          className="cp-rec-sel"
          style={{ left: sel.x, top: sel.y, width: sel.w, height: sel.h }}
          onPointerDown={(e) => onDown(e, "move")}
        >
          <span className="h nw" onPointerDown={(e) => onDown(e, "resize", "nw")} />
          <span className="h ne" onPointerDown={(e) => onDown(e, "resize", "ne")} />
          <span className="h sw" onPointerDown={(e) => onDown(e, "resize", "sw")} />
          <span className="h se" onPointerDown={(e) => onDown(e, "resize", "se")} />
          <span className="sz num">
            {Math.round(sel.w)} × {Math.round(sel.h)}
          </span>
        </div>
      )}
      <div className="cp-rec-pickbar" onPointerDown={(e) => e.stopPropagation()}>
        <span className="tip">{sel ? `${Math.round(sel.w)} × ${Math.round(sel.h)}` : t("Drag to select an area")}</span>
        <span className="sep" />
        <Button size="sm" variant="secondary" onClick={onCancel}>
          {t("Cancel")}
        </Button>
        <Button size="sm" disabled={!sel} onClick={() => sel && onConfirm(sel)}>
          {t("Use this area")}
        </Button>
      </div>
    </div>
  );
}
