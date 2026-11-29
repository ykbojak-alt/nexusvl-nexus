

import { HugeiconsIcon } from "@hugeicons/react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useCallback, useEffect, useId, useState, type ReactNode } from "react";
import { IconButton, type IconButtonProps } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { t } from "@/i18n";
import { fileSrc } from "@/lib/bridge";
import { clock, since } from "@/lib/format";
import bilibili from "@/assets/img/bilibili.svg";
import instagram from "@/assets/img/instagram.svg";
import tiktok from "@/assets/img/tiktok.svg";
import x from "@/assets/img/x.svg";
import youtube from "@/assets/img/youtube.svg";


export type HugeIcon = readonly (readonly [string, { readonly [key: string]: string | number }])[];

export function Icon({ icon, size = 16, stroke = 1.75, className }: { icon: HugeIcon; size?: number; stroke?: number; className?: string }) {
  return <HugeiconsIcon icon={icon as never} size={size} strokeWidth={stroke} className={className} />;
}


const MARK = "M4 8V5a1 1 0 0 1 1-1h3M16 4h3a1 1 0 0 1 1 1v3M20 16v3a1 1 0 0 1-1 1h-3M8 20H5a1 1 0 0 1-1-1v-3";


export function NexusVLLogo({ size = 22 }: { size?: number }) {

  const gid = "cp-logo-" + useId().replace(/[^a-zA-Z0-9_-]/g, "");
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" aria-hidden style={{ flex: "none", display: "block" }}>
      <defs>
        <linearGradient id={gid} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#2e2e30" />
          <stop offset="1" stopColor="#0e0e0f" />
        </linearGradient>
      </defs>
      <path d="M0 18C0 5.4 5.4 0 18 0h28c12.6 0 18 5.4 18 18v28c0 12.6-5.4 18-18 18H18C5.4 64 0 58.6 0 46Z" fill={`url(#${gid})`} />
      <g transform="translate(14.6 14.6) scale(1.45)" fill="none" stroke="#fff" strokeWidth="2.35" strokeLinecap="round" strokeLinejoin="round">
        <path d={MARK} />
        <circle cx="12" cy="12" r="2.6" />
      </g>
    </svg>
  );
}



const SITE: [RegExp, string][] = [
  [/youtube|youtu\.be/, youtube],
  [/bilibili|b23\.tv/, bilibili],
  [/douyin|tiktok/, tiktok],

  [/^x$|(^|[/.])x\.com|twitter/, x],
  [/instagram/, instagram],
];


export function siteIconOf(key?: string | null): string | undefined {
  if (!key) return undefined;
  const k = key.toLowerCase();
  return SITE.find(([re]) => re.test(k))?.[1];
}

export function SiteIcon({ site, size = 13 }: { site?: string | null; size?: number }) {
  const src = siteIconOf(site);
  if (src) return <img className="cp-site-ico" src={src} alt="" width={size} height={size} />;
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden style={{ flex: "none" }}>
      <circle cx="12" cy="12" r="9" />
      <path d="M3 12h18M12 3c2.5 3 2.5 15 0 18M12 3c-2.5 3-2.5 15 0 18" />
    </svg>
  );
}




export function Thumb({ src, dur, site, className = "cp-thumb" }: { src?: string | null; dur?: string; site?: string | null; className?: string }) {
  const url = fileSrc(src);
  if (!url) {
    const ico = siteIconOf(site);
    return (
      <div className={`${className} is-empty`}>
        {ico ? (
          <img src={ico} alt="" />
        ) : (
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden>
            <rect x="3" y="5" width="18" height="14" rx="3" />
            <path d="M10 9.5v5l4-2.5-4-2.5Z" fill="currentColor" stroke="none" />
          </svg>
        )}
      </div>
    );
  }
  return (
    <div className={className}>
      <Cover key={url} url={url} />
      {dur && <span className="dur">{dur}</span>}
    </div>
  );
}


const shownCovers = new Set<string>();




function Cover({ url }: { url: string }) {
  const [on, setOn] = useState(() => shownCovers.has(url));
  const show = useCallback(() => {
    shownCovers.add(url);
    setOn(true);
  }, [url]);

  const ref = useCallback(
    (el: HTMLImageElement | null) => {
      if (el && !el.hasAttribute("data-on") && el.complete && el.naturalWidth) {
        el.setAttribute("data-on", "");
        show();
      }
    },
    [show],
  );
  return <img ref={ref} className="cp-cover" src={url} alt="" draggable={false} referrerPolicy="no-referrer" data-on={on || undefined} onLoad={show} />;
}




export function ProgressBar({ p, tone, indeterminate, tick = 300, label }: { p: number; tone?: "paused" | "err"; indeterminate?: boolean; tick?: number; label?: string }) {
  const v = Math.max(0, Math.min(1, isFinite(p) ? p : 0));
  return (
    <div
      className="cp-progress"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={indeterminate ? undefined : Math.round(v * 100)}
      data-tone={tone}
      data-indeterminate={indeterminate || undefined}
      style={{ ["--tick" as string]: `${tick}ms` }}
    >
      <i style={indeterminate ? undefined : { clipPath: `inset(0 ${(1 - v) * 100}% 0 0 round 99px)` }} />
    </div>
  );
}


export function MiniRing({ p, busy }: { p: number; busy?: boolean }) {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden style={{ transform: "rotate(-90deg)", flex: "none" }}>
      <circle cx="8" cy="8" r="6" fill="none" stroke="rgba(0,0,0,.12)" strokeWidth="2" />
      {!busy && <circle cx="8" cy="8" r="6" fill="none" stroke="var(--accent)" strokeWidth="2" pathLength={100} strokeDasharray={`${Math.max(0, Math.min(1, p)) * 100} 100`} strokeLinecap="round" />}
      {busy && <circle className="cp-pulse" cx="8" cy="8" r="2.5" fill="var(--ink-3)" />}
    </svg>
  );
}


export function Elapsed({ from, asClock }: { from: number; asClock?: boolean }) {
  const [, tick] = useState(0);
  useEffect(() => {
    const t = setInterval(() => tick((n) => n + 1), asClock ? 250 : 100);
    return () => clearInterval(t);
  }, [asClock]);
  return <span className="cp-elapsed num">{asClock ? clock(Math.floor(Math.max(0, Date.now() - from) / 1000)) || "0:00" : since(from)}</span>;
}


export function Countdown({ until, children }: { until: number; children: (left: number) => ReactNode }) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(t);
  }, []);
  const left = Math.max(0, Math.ceil((until - now) / 1000));

  const [total] = useState(() => Math.max(0.2, (until - Date.now()) / 1000));

  const reduce = useReducedMotion();
  const steps = reduce ? { animation: "none", strokeDashoffset: (1 - left / Math.ceil(total)) * 100 } : undefined;
  return (
    <div className="cp-countdown" style={{ ["--countdown" as string]: `${total}s` }}>
      <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden>
        <circle cx="8" cy="8" r="6" fill="none" stroke="rgba(0,0,0,.12)" strokeWidth="2" />
        <circle className="run" cx="8" cy="8" r="6" fill="none" stroke="var(--accent)" strokeWidth="2" strokeLinecap="round" pathLength={100} style={steps} />
      </svg>
      <span>{children(left)}</span>
    </div>
  );
}



export type StepState = "done" | "now" | "todo" | "err";
export type Step = { label: string; sub?: ReactNode; s: StepState; fresh?: boolean; trail?: ReactNode };


export function StepTimeline({ steps }: { steps: Step[] }) {
  return (
    <ol className="cp-steps">
      {steps.map((st) => (
        <li key={st.label} className="cp-step" data-s={st.s}>
          <svg className="ico" viewBox="0 0 18 18" fill="none" aria-hidden>
            {st.s === "done" && (
              <>
                <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" pathLength={100} className={`cp-draw${st.fresh ? " go" : ""}`} />
                <path
                  d="M5.9 9.2l2.1 2.1 4.1-4.4"
                  stroke="currentColor"
                  strokeWidth="1.7"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                  pathLength={100}
                  className={`cp-draw${st.fresh ? " go late" : ""}`}
                />
              </>
            )}
            {st.s === "now" && (
              <>
                <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeOpacity=".35" strokeWidth="1.5" />
                <circle className="cp-pulse" cx="9" cy="9" r="3.4" fill="currentColor" />
              </>
            )}
            {st.s === "todo" && <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" />}
            {st.s === "err" && (
              <>
                <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" />
                <path d="M9 5.6v4" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
                <circle cx="9" cy="12.3" r="1" fill="currentColor" />
              </>
            )}
          </svg>
          <div className="body">
            <div className="label">{st.label}</div>
            {st.sub && <div className="sub">{st.sub}</div>}
          </div>
          {st.trail}
        </li>
      ))}
    </ol>
  );
}







const SWAP_IN = { opacity: 1, transform: "translateY(0px)", filter: "blur(0px)", transitionEnd: { transform: "none", filter: "none" } };
export function Swap({ k, children, className }: { k: string; children: ReactNode; className?: string }) {
  const reduce = useReducedMotion();
  const off = (y: number) => (reduce ? { opacity: 0 } : { opacity: 0, transform: `translateY(${y}px)`, filter: "blur(4px)" });
  return (
    <div className={className} style={{ position: "relative" }}>
      <AnimatePresence mode="popLayout" initial={false}>
        <motion.div key={k} initial={off(-8)} animate={reduce ? { opacity: 1 } : SWAP_IN} exit={off(8)} transition={{ type: "spring", duration: 0.3, bounce: 0 }}>
          {children}
        </motion.div>
      </AnimatePresence>
    </div>
  );
}




const ICON_IN = { opacity: 1, transform: "scale(1)", filter: "blur(0px)", transitionEnd: { filter: "none" } };
export function IconSwap({ k, children }: { k: string; children: ReactNode }) {
  const reduce = useReducedMotion();
  const hidden = reduce ? { opacity: 0 } : { opacity: 0, transform: "scale(0.5)", filter: "blur(4px)" };
  return (
    <span style={{ display: "grid", placeItems: "center" }}>
      <AnimatePresence mode="wait" initial={false}>
        <motion.span key={k} initial={hidden} animate={reduce ? { opacity: 1 } : ICON_IN} exit={hidden} transition={{ duration: 0.1 }} style={{ display: "grid" }}>
          {children}
        </motion.span>
      </AnimatePresence>
    </span>
  );
}



const fmtTone = (f: string) => {
  f = f.toUpperCase();
  if (/PRORES|MOV/.test(f)) return "slate";
  if (/WEBM|MKV/.test(f)) return "web";
  if (/MP3|AAC|FLAC|WAV|M4A|OPUS/.test(f)) return "audio";
  if (/SRT|VTT|TXT|JSON|ASS/.test(f)) return "text";
  if (/PNG|JPG|JPEG|WEBP|AVIF|GIF/.test(f)) return "image";
  if (/M3U8|HLS/.test(f)) return "stream";
  return "video";
};

export function FileIcon({ fmt, size }: { fmt: string; size?: "lg" }) {
  const label = fmt.replace(/ 422$/, "").replace("ProRes", "PRORES").toUpperCase();
  return <span className="cp-file" data-ext={label} data-tone={fmtTone(fmt)} data-size={size} role="img" aria-label={t("{fmt} file", { fmt })} />;
}





export function TipIcon({ tip, ...p }: IconButtonProps & { tip?: string }) {
  return (
    <Tooltip content={tip ?? p.label}>
      <IconButton title="" {...p} />
    </Tooltip>
  );
}






const FADE = { duration: 0.15, ease: [0.25, 0.1, 0.25, 1] } as const;

export function Collapse({ open, children }: { open: boolean; children: ReactNode }) {
  const reduce = useReducedMotion();
  return (
    <AnimatePresence initial={false}>
      {open && (
        <motion.div
          style={{ overflow: "hidden" }}
          initial={reduce ? { opacity: 0 } : { height: 0, opacity: 0 }}
          animate={reduce ? { opacity: 1, transition: FADE } : { height: "auto", opacity: 1, transition: { duration: 0.27, ease: [0.25, 1, 0.5, 1] } }}
          exit={reduce ? { opacity: 0, transition: FADE } : { height: 0, opacity: 0, transition: { duration: 0.2, ease: [0.23, 1, 0.32, 1] } }}
        >
          {children}
        </motion.div>
      )}
    </AnimatePresence>
  );
}
