import { t } from "@/i18n";
import { useCallback, useRef, useState, type ReactNode } from "react";
import { Icon } from "@/parts";
import { ArrowDown01Icon, ArrowUp01Icon } from "@hugeicons/core-free-icons";

// W-073 P3: Concat inspector controls vocabulary (spec 03-inspector.md
// §Controls). cx-theme styled: Param = label + drag-scrub value + reset;
// Section = collapsible group; plus Switch/Select/Segmented/Rail/Colour.

export type ParamFormat = "plain" | "percent" | "deg" | "db" | "sec" | "ratio" | "int";

function fmt(v: number, format: ParamFormat, unit?: string): string {
  switch (format) {
    case "percent": return `${(v * 100).toFixed(v * 100 % 1 === 0 ? 0 : 1)}%`;
    case "deg": return `${v.toFixed(0)}°`;
    case "db": return `${v > 0 ? "+" : ""}${v.toFixed(1)} dB`;
    case "sec": return `${v.toFixed(2)}s`;
    case "ratio": return `×${v.toFixed(2)}`;
    case "int": return String(Math.round(v));
    default: return unit ? `${v}${unit}` : String(Math.round(v * 100) / 100);
  }
}

/**
 * One editable parameter row: label, drag-scrub value field, min/max/step,
 * reset-to-default. `onCommit` fires once per gesture/keystroke-commit —
 * callers map it to one undo step.
 */
export function Param({
  label,
  value,
  min,
  max,
  step = 0,
  defaultValue,
  format = "plain",
  unit,
  disabled,
  onCommit,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  defaultValue?: number;
  format?: ParamFormat;
  unit?: string;
  disabled?: boolean;
  onCommit: (v: number) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const drag = useRef<{ x: number; v: number } | null>(null);

  const clampStep = (v: number) => {
    let n = Math.min(max, Math.max(min, v));
    if (step > 0) n = min + Math.round((n - min) / step) * step;
    return n;
  };

  const onPointerDown = useCallback(
    (e: React.PointerEvent<HTMLInputElement>) => {
      if (disabled) return;
      e.preventDefault();
      drag.current = { x: e.clientX, v: value };
      const span = Math.max(1e-6, max - min);
      const sens = span / 200; // full range across ~200px drag
      const move = (ev: PointerEvent) => {
        if (!drag.current) return;
        const dv = (ev.clientX - drag.current.x) * sens * (step > 0 ? 1 : 1);
        onCommit(clampStep(drag.current.v + dv));
      };
      const up = () => {
        drag.current = null;
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
    },
    [disabled, value, min, max, step, onCommit],
  );

  const shown = draft ?? fmt(value, format, unit);
  const numeric = Number(String(draft ?? value).replace(/[^0-9.\-+]/g, ""));

  return (
    <div className="cx-param">
      <span className="cx-param-label" title={label}>{label}</span>
      <input
        className="cx-field cx-param-value"
        value={shown}
        disabled={disabled}
        inputMode="decimal"
        onFocus={(e) => {
          setDraft(String(value));
          e.currentTarget.select();
        }}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          if (draft != null && Number.isFinite(numeric)) onCommit(clampStep(numeric));
          setDraft(null);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") (e.target as HTMLInputElement).blur();
          if (e.key === "Escape") {
            setDraft(null);
            (e.target as HTMLInputElement).blur();
          }
        }}
        onPointerDown={onPointerDown}
      />
      {defaultValue != null && defaultValue !== value && !disabled && (
        <button
          type="button"
          className="cx-param-reset"
          title={t("Reset")}
          onClick={() => onCommit(defaultValue)}
        >
          ↺
        </button>
      )}
    </div>
  );
}

/** Collapsible inspector section: title + optional summary + chevron. */
export function Section({
  title,
  summary,
  defaultOpen = true,
  children,
}: {
  title: string;
  summary?: string;
  defaultOpen?: boolean;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div className="cx-section">
      <button type="button" className="cx-section-head" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
        <span className="cx-section-title">{title}</span>
        {summary && <span className="cx-section-summary">{summary}</span>}
        <Icon icon={open ? ArrowUp01Icon : ArrowDown01Icon} size={13} />
      </button>
      {open && <div className="cx-section-body">{children}</div>}
    </div>
  );
}

export function Subhead({ children }: { children: ReactNode }) {
  return <div className="cx-subhead">{children}</div>;
}

export function Note({ children }: { children: ReactNode }) {
  return <div className="cx-note">{children}</div>;
}

export function Switch({
  checked,
  onChange,
  disabled,
  label,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
  label?: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      className="cx-switch"
      data-on={checked ? "" : undefined}
      disabled={disabled}
      onClick={() => onChange(!checked)}
    >
      <span className="cx-switch-knob" />
    </button>
  );
}

export function SwitchRow({
  label,
  checked,
  onChange,
  disabled,
}: {
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
  disabled?: boolean;
}) {
  return (
    <div className="cx-switchrow">
      <span>{label}</span>
      <Switch checked={checked} onChange={onChange} disabled={disabled} label={label} />
    </div>
  );
}

export function SelectField({
  value,
  options,
  onChange,
  disabled,
}: {
  value: string;
  options: { value: string; label: string }[];
  onChange: (v: string) => void;
  disabled?: boolean;
}) {
  return (
    <select className="cx-field cx-select" value={value} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
      {options.map((o) => (
        <option key={o.value} value={o.value}>{o.label}</option>
      ))}
    </select>
  );
}

/** Exclusive option row (Concat SegmentedControl). */
export function Segmented<T extends string>({
  value,
  options,
  onChange,
  disabled,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
}) {
  return (
    <div className="cx-segmented" role="tablist">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="tab"
          aria-selected={value === o.value}
          className="cx-seg"
          data-active={value === o.value ? "" : undefined}
          disabled={disabled}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

/** Horizontal rail slider 0..1 (or min..max). */
export function Rail({
  value,
  min = 0,
  max = 1,
  onCommit,
  disabled,
  label,
}: {
  value: number;
  min?: number;
  max?: number;
  onCommit: (v: number) => void;
  disabled?: boolean;
  label?: string;
}) {
  return (
    <input
      type="range"
      className="cx-rail"
      aria-label={label}
      min={min}
      max={max}
      step={(max - min) / 200}
      value={value}
      disabled={disabled}
      onChange={(e) => onCommit(Number(e.target.value))}
    />
  );
}

/** Colour swatch + native picker. */
export function ColourField({
  value,
  onCommit,
  disabled,
  label,
}: {
  value: string;
  onCommit: (v: string) => void;
  disabled?: boolean;
  label?: string;
}) {
  return (
    <label className="cx-colour">
      <input
        type="color"
        value={/^#[0-9a-fA-F]{6}$/.test(value) ? value : "#ffffff"}
        disabled={disabled}
        onChange={(e) => onCommit(e.target.value)}
        aria-label={label}
      />
      <span className="cx-colour-hex">{value}</span>
    </label>
  );
}
