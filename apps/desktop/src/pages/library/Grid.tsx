



import { memo, useCallback, useState, type KeyboardEvent, type MouseEvent } from "react";
import { Loading, Skeleton } from "@/components/ui/skeleton";
import { t } from "@/i18n";
import { fileSrc } from "@/lib/bridge";
import { FileIcon, SiteIcon } from "@/parts";
import { useWave } from "./data";
import { SourceBadge } from "./SourceBadge";
import { dayLabel, isAudio, isImage, isVideo, isWeb, metaFmt, siteKey, siteName, type Asset } from "./model";





export function Wave({ a, bars, className = "lib-wave" }: { a: Asset; bars: number; className?: string }) {
  const peaks = useWave(a.exists ? a : null, bars);
  return (
    <div className={className} data-ready={peaks ? "" : undefined} aria-hidden>
      {Array.from({ length: bars }, (_, i) => {
        const p = peaks ? peaks[Math.floor((i * peaks.length) / bars)] ?? 0 : 0.08;
        return <i key={i} style={{ transform: `scaleY(${Math.max(0.06, Math.min(1, p)).toFixed(3)})` }} />;
      })}
    </div>
  );
}




const shownThumbs = new Set<string>();




function Img({ src }: { src: string }) {
  const [on, setOn] = useState(() => shownThumbs.has(src));
  const show = useCallback(() => {
    shownThumbs.add(src);
    setOn(true);
  }, [src]);

  const ref = useCallback(
    (el: HTMLImageElement | null) => {
      if (el && !el.hasAttribute("data-on") && el.complete && el.naturalWidth) {
        el.setAttribute("data-on", "");
        show();
      }
    },
    [show],
  );
  return <img ref={ref} src={src} alt="" draggable={false} loading="lazy" decoding="async" data-on={on || undefined} onLoad={show} />;
}


export function Cover({ a, bars = 32 }: { a: Asset; bars?: number }) {
  if (isAudio(a)) return <Wave a={a} bars={bars} />;
  const src = fileSrc(a.thumb) || (isImage(a) && a.exists ? fileSrc(a.path) : "");

  if (src && (isVideo(a) || isImage(a) || isWeb(a))) return <Img key={src} src={src} />;
  return (
    <div className="lib-cover-file">
      <FileIcon fmt={a.fmt || "FILE"} size="lg" />
    </div>
  );
}



const Check = () => (
  <svg viewBox="0 0 16 16" width="12" height="12" fill="none" aria-hidden>
    <path d="M3.5 8.4l2.9 2.9 6.1-6.6" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" />
  </svg>
);

export type TileProps = {
  a: Asset;
  selected: boolean;

  pick: number;

  numbered: boolean;

  progress: number | null;

  focusable: boolean;
  onPress: (a: Asset, e: MouseEvent) => void;
  onPick: (a: Asset) => void;
  onOpen: (a: Asset) => void;
  onKey: (a: Asset, e: KeyboardEvent<HTMLDivElement>) => void;
};

export const Tile = memo(function Tile({ a, selected, pick, numbered, progress, focusable, onPress, onPick, onOpen, onKey }: TileProps) {
  return (
    <div
      className="cp-tile lib-tile"
      role="option"
      aria-selected={selected}
      aria-label={a.title}
      data-id={a.id}
      data-gone={!a.exists || undefined}
      data-picked={pick > 0 || undefined}
      tabIndex={focusable ? 0 : -1}
      onClick={(e) => onPress(a, e)}
      onDoubleClick={() => a.exists && onOpen(a)}
      onKeyDown={(e) => onKey(a, e)}
    >
      <div className="cp-tile-media" data-kind={a.type}>
        <Cover a={a} />
        {a.dur && <span className="dur">{a.dur}</span>}
        <span
          className="lib-pick"
          data-on={pick > 0 || undefined}
          aria-hidden
          onClick={(e) => {
            e.stopPropagation();
            onPick(a);
          }}
        >
          {pick > 0 && (numbered ? <b className="num">{pick}</b> : <Check />)}
        </span>
        {progress != null && (
          <span className="lib-tprog" data-queued={progress < 0 || undefined}>
            <i style={{ clipPath: `inset(0 ${100 - Math.max(0, Math.min(100, progress))}% 0 0)` }} />
          </span>
        )}
      </div>
      <div className="cp-tile-title">{a.title}</div>
      <div className="cp-meta">
        {a.exists ? (
          <>
            <SourceBadge a={a} />
            <SiteIcon site={siteKey(a)} size={13} />
            <span className="u">{siteName(a)}</span>
            <span>·</span>
            <span className="num">{metaFmt(a)}</span>
            <span>·</span>
            <span className="t">{dayLabel(a.created_at, a.when)}</span>
          </>
        ) : (
          <span className="lib-gone">{t("File is missing")}</span>
        )}
      </div>
    </div>
  );
});


export function GridSkeleton() {
  return (
    <Loading label={t("Loading Library")} className="cp-grid lib-grid lib-skel">
      {Array.from({ length: 9 }, (_, i) => (
        <div key={i} className="cp-tile lib-tile" aria-hidden>
          <Skeleton height="auto" radius={9} className="lib-skel-media" />
          <Skeleton line={22} height={11} width={`${62 + ((i * 17) % 30)}%`} className="lib-skel-t" />
          <Skeleton line={18} height={9} width={`${40 + ((i * 11) % 24)}%`} className="lib-skel-m" />
        </div>
      ))}
    </Loading>
  );
}
