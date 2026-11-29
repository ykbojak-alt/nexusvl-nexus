
import type { ReactNode } from "react";
import { Icon, type HugeIcon } from "@/parts";

export type Tile = { src?: string; at?: string; dur: string };



export function LinkButton({
  href,
  variant = "primary",
  size = "lg",
  icon,
  children,
  external,
  label,
}: {
  href: string;
  variant?: "primary" | "secondary" | "ghost";
  size?: "sm" | "md" | "lg";
  icon?: HugeIcon;
  children: ReactNode;
  external?: boolean;

  label?: string;
}): ReactNode {
  return (
    <a className="ui-button cp-pill site-btn" data-variant={variant} data-size={size} data-ready href={href} aria-label={label} {...(external ? { target: "_blank", rel: "noreferrer" } : {})}>
      {icon && (
        <span className="ui-button__icon" aria-hidden="true">
          <Icon icon={icon} size={size === "sm" ? 15 : 17} />
        </span>
      )}
      <span className="ui-button__label">{children}</span>
    </a>
  );
}



export function ArrowGlyph({ size = 40, tilt = 0 }: { size?: number; tilt?: number }): ReactNode {
  return (
    <svg width={size} height={size} viewBox="0 0 32 32" overflow="visible" aria-hidden>
      <path d="M16 3 27 28l-11-5.5L5 28Z" transform={tilt ? `rotate(${tilt} 16 3)` : undefined} fill="#141414" stroke="#fff" strokeWidth="2" strokeLinejoin="round" />
    </svg>
  );
}


export function Wave(): ReactNode {
  const bars = [6, 12, 20, 14, 26, 18, 30, 22, 34, 24, 30, 16, 26, 20, 12, 22, 28, 14, 20, 10, 16, 8];
  return (
    <svg viewBox="0 0 132 40" aria-hidden>
      {bars.map((h, i) => (
        <rect key={i} x={i * 6} y={20 - h / 2} width="2.4" height={h} rx="1.2" fill="rgba(255,255,255,.82)" />
      ))}
    </svg>
  );
}
