import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { t } from "@/i18n";
import { Button } from "@/components/ui/button";
import type { Rect } from "../record/types";

const MIN = 40;

type Drag =
  | { mode: "new"; sx: number; sy: number }
  | { mode: "move"; sx: number; sy: number; o: Rect }
  | { mode: "resize"; sx: number; sy: number; o: Rect; corner: "nw" | "ne" | "sw" | "se" };

/// Display source descriptor — mirrors the backend `recorder_sources` payload.
type DisplayInfo = {
  id: string;
  title: string;
  width: number;
  height: number;
  isPrimary: boolean;
};

/// The backend returns raw display pixel dimensions. We cannot ask the OS for the
/// monitor's effective DPI from the webview, so we estimate a scale factor relative
/// to a 1920×1080 reference. In production the Rust backend (`recorder_sources`) will
/// carry an explicit `scaleFactor` per display; until then this keeps the DIP↔physical
/// conversion (ARCH R2 §1.2) honest instead of a hard-coded 1.0.
function estimateScale(display: DisplayInfo): number {
  const wRatio = display.width > 0 ? display.width / 1920 : 1;
  const hRatio = display.height > 0 ? display.height / 1080 : 1;
  const raw = (wRatio + hRatio) / 2;
  return Math.max(0.5, Math.min(4.0, raw));
}

/// Convert a window-pixel rect into a display-local DIP rect for the given scale.
/// This is the R2 coordinate contract: the picker works in window/CSS pixels, and the
/// backend expects display-local logical points for display sources.
function windowToDip(r: Rect, scale: number): Rect {
  const s = scale > 0 ? scale : 1;
  return { x: r.x / s, y: r.y / s, w: r.w / s, h: r.h / s };
}

/// Full-window overlay to draw the capture area. Drag on empty space to make a fresh
/// selection, drag inside to move it, grab a corner to resize. Esc cancels, Enter confirms.
/// On confirm the selection is converted from window pixels to display-local DIPs using
/// the chosen display's scale factor (ARCH R2), and passed to the page as `spec.area`.
/// With no backend sources it degrades to raw window pixels (scale 1.0).
export function AreaPicker({
  initial,
  onCancel,
  onConfirm,
  displays,
  selectedDisplayId,
  onSelectDisplay,
}: {
  initial: Rect | null;
  onCancel: () => void;
  onConfirm: (r: Rect) => void;
  displays?: ReadonlyArray<DisplayInfo>;
  selectedDisplayId?: string | null;
  onSelectDisplay?: (id: string) => void;
}) {
  const [sel, setSel] = useState<Rect | null>(initial);
  const drag = useRef<Drag | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);

  const scale = useMemo(() => {
    const list = displays ?? [];
    const chosen = list.find((d) => d.id === selectedDisplayId) ?? list.find((d) => d.isPrimary) ?? list[0];
    return chosen ? estimateScale(chosen) : 1.0;
  }, [displays, selectedDisplayId]);

  const confirm = useCallback(() => {
    if (!sel) return;
    onConfirm(windowToDip(sel, scale));
  }, [sel, scale, onConfirm]);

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
      else if (e.key === "Enter") confirm();
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
    addEventListener("keydown", key);
    return () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      removeEventListener("keydown", key);
    };
  }, [clamp, onCancel, confirm]);

  const dip = sel ? windowToDip(sel, scale) : null;
  const displayList = displays ?? [];

  return (
    <div className="cp-rec-area" ref={rootRef} onPointerDown={(e) => onDown(e, "new")} role="presentation">
      <div className="desk" />

                    {displayList.length > 0 && (
        <div className="cp-rec-area-displays" onPointerDown={(e) => e.stopPropagation()}>
          <span className="lab">{t("Display")}</span>
          {displayList.map((d) => (
            <button
              type="button"
              key={d.id}
              className={`cp-rec-area-display${d.id === selectedDisplayId ? " on" : ""}`}
              onClick={() => onSelectDisplay?.(d.id)}
            >
              <b>{d.title}</b>
              <span className="num">
                {d.width}×{d.height}
              </span>
              {d.isPrimary && <span className="pri">{t("Primary")}</span>}
            </button>
          ))}
        </div>
      )}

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
            {dip && (Math.round(dip.w) !== Math.round(sel.w) || Math.round(dip.h) !== Math.round(sel.h)) ? (
              <i className="dip">
                {Math.round(dip.w)} × {Math.round(dip.h)} DIP
              </i>
            ) : null}
          </span>
        </div>
      )}

      <div className="cp-rec-pickbar" onPointerDown={(e) => e.stopPropagation()}>
        <span className="tip">
          {dip
            ? `${Math.round(dip.w)} × ${Math.round(dip.h)}${scale !== 1 ? ` · ${t("Scale")} ${scale.toFixed(2)}×` : ""}`
            : t("Drag to select an area")}
        </span>
        <span className="sep" />
        <Button size="sm" variant="secondary" onClick={onCancel}>
          {t("Cancel")}
        </Button>
        <Button size="sm" disabled={!sel} onClick={confirm}>
          {t("Use this area")}
        </Button>
      </div>
    </div>
  );
}