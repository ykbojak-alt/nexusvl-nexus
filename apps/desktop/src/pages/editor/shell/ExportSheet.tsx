import { t, tAny, type Key } from "@/i18n";
import { useEffect, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Icon } from "@/parts";
import { Folder01Icon } from "@hugeicons/core-free-icons";
import { estimatedSizeBytes, formatBytes, recommendedBitrateMbps } from "./exportMath";

// W-073 P6: Concat-parity export sheet (spec 06-export.md).
// Controls map onto the engine's explicit export.* overrides:
// resolution ladder (short sides 2160/1440/1080/720 + source), fps,
// codec h264/hevc/vp9/av1 (engine software+hw probe), container mp4/mov,
// bitrate Mbps + quality tier, include-annotations.
// NOT yet: ten-bit, HDR, ProRes/VP9-alpha, .cube — engine E5-CORE scope.

export type ExportSheetOpts = {
  container?: string;
  videoCodec?: string;
  fps?: number;
  resolution?: { w: number; h: number };
  aspect?: string;
  quality?: string;
  bitrateKbps?: number;
  outputPath?: string | null;
  includeAnnotations?: boolean;
  // W-076 engine parity
  colorRange?: "limited" | "full";
  colorspace?: string;
  pixelFormat?: string;
};

const CODECS = [
  { id: "h264", label: "H.264", note: "Plays everywhere · largest", sizeFactor: 1.0 },
  { id: "hevc", label: "HEVC", note: "About half the size", sizeFactor: 0.6 },
  { id: "av1", label: "AV1", note: "Smallest · slower encode", sizeFactor: 0.5 },
  { id: "vp9", label: "VP9", note: "Small · less compatible", sizeFactor: 0.8 },
] as const;

const SHORT_SIDES = [2160, 1440, 1080, 720];
const FPS_CHOICES = [23.976, 24, 25, 29.97, 30, 48, 50, 59.94, 60, 120, 240];
const QUALITIES = ["draft", "balanced", "high", "archive"] as const;
const QUALITY_LABEL: Record<(typeof QUALITIES)[number], Key> = {
  draft: "Draft",
  balanced: "Balanced",
  high: "High",
  archive: "Archive",
};

function even(n: number) {
  return Math.max(2, Math.round(n / 2) * 2);
}

/** Resolution ladder: short side scaled to the project aspect, even pixels. */
export function resolutionOptions(cw: number, ch: number) {
  const aspect = cw / Math.max(1, ch);
  const opts = [{ w: cw, h: ch, label: t("Source"), own: true }];
  for (const short of SHORT_SIDES) {
    const w = aspect >= 1 ? even(short * aspect) : even(short);
    const h = aspect >= 1 ? even(short) : even(short / aspect);
    opts.push({ w, h, label: `${w} × ${h}`, own: false });
  }
  // dedupe identical sizes, keep source first
  const seen = new Set<string>();
  return opts.filter((o) => {
    const k = `${o.w}x${o.h}`;
    if (seen.has(k)) return false;
    seen.add(k);
    return true;
  });
}

export function ExportSheet({
  open,
  onOpenChange,
  projectTitle,
  captureW,
  captureH,
  projectFps,
  durationMs,
  folder,
  fileName,
  includeAnnotations,
  exporting,
  pct,
  stageLabel,
  done,
  outputPath,
  onPickFolder,
  onFileName,
  onIncludeAnnotations,
  onExport,
  onCancelExport,
  onReveal,
  onAgain,
}: {
  open: boolean;
  onOpenChange: (o: boolean) => void;
  projectTitle: string;
  captureW: number;
  captureH: number;
  projectFps: number;
  durationMs: number;
  folder: string | null;
  fileName: string;
  includeAnnotations: boolean;
  exporting: boolean;
  pct: number;
  stageLabel: string;
  done: boolean;
  outputPath: string | null;
  onPickFolder: () => void;
  onFileName: (v: string) => void;
  onIncludeAnnotations: (v: boolean) => void;
  onExport: (opts: ExportSheetOpts) => void;
  onCancelExport: () => void;
  onReveal: (path: string) => void;
  onAgain: () => void;
}) {
  const [res, setRes] = useState(0);
  const [fps, setFps] = useState(0);
  const [codec, setCodec] = useState<string>("h264");
  const [bitrate, setBitrate] = useState("");
  const [quality, setQuality] = useState<string>("balanced");

  const resOpts = useMemo(() => resolutionOptions(captureW, captureH), [captureW, captureH]);
  const fpsOpts = useMemo(() => {
    const own = Math.round(projectFps);
    const list = [own, ...FPS_CHOICES.filter((f) => f !== own)];
    return [...new Set(list)].sort((a, b) => a - b);
  }, [projectFps]);

  // Reset to defaults each time the sheet opens. Concat defaults to the
  // 1080 rung of the ladder (spec 06: `default resolution = 2`), not source.
  useEffect(() => {
    if (open) {
      const opts = resolutionOptions(captureW, captureH);
      let best = 0;
      let bestDist = Infinity;
      opts.forEach((o, i) => {
        const d = Math.abs(Math.min(o.w, o.h) - 1080);
        if (d < bestDist) {
          bestDist = d;
          best = i;
        }
      });
      setRes(best);
      setFps(0);
      setCodec("h264");
      setBitrate("");
      setQuality("balanced");
    }
  }, [open, captureW, captureH]);

  if (!open) return null;

  const selRes = resOpts[Math.min(res, resOpts.length - 1)];
  const selFps = fpsOpts[Math.min(fps, fpsOpts.length - 1)];
  const mbps = bitrate.trim() === "" ? null : Math.max(0.5, Number(bitrate) || 0);
  // Empty field = Concat "auto": the YouTube-table recommendation drives the
  // size estimate; the engine still resolves bitrate from the quality tier.
  const recMbps = recommendedBitrateMbps(Math.min(selRes.w, selRes.h), selFps, codec);
  const effKbps = mbps != null ? Math.round(mbps * 1000) : Math.round(recMbps * 1000);
  const estSize = formatBytes(estimatedSizeBytes(effKbps, durationMs));
  const facts = `${selRes.w} × ${selRes.h} · ${selFps} fps`;
  const dur = `${Math.floor(durationMs / 60000)}:${String(Math.floor((durationMs % 60000) / 1000)).padStart(2, "0")}`;

  const submit = () => {
    const name = fileName.trim() || projectTitle;
    const out = folder ? `${folder.replace(/[\\/]+$/, "")}/${name.replace(/[\\/]/g, "-")}` : null;
    onExport({
      container: codec === "vp9" ? "mov" : "mp4",
      videoCodec: codec,
      fps: selFps === Math.round(projectFps) ? undefined : selFps,
      resolution: selRes.own ? undefined : { w: selRes.w, h: selRes.h },
      quality,
      bitrateKbps: mbps != null ? Math.round(mbps * 1000) : undefined,
      outputPath: out,
      includeAnnotations,
    });
  };

  return (
    <div className="cx-sheet-scrim" onClick={() => !exporting && onOpenChange(false)}>
      <div className="cx-sheet" role="dialog" aria-label={t("Export")} onClick={(e) => e.stopPropagation()}>
        <div className="cx-sheet-head">
          <span className="cx-sheet-title">{t("Export")}</span>
          <span className="cx-sheet-sub">{projectTitle}</span>
        </div>
        <div className="cx-sheet-body">
          <div className="cx-sheet-grid">
            <label className="cx-sheet-field">
              <span>{t("Name")}</span>
              <input className="cx-field" value={fileName} onChange={(e) => onFileName(e.target.value)} disabled={exporting} />
            </label>
            <label className="cx-sheet-field">
              <span>{t("Folder")}</span>
              <button type="button" className="cx-field cx-sheet-folder" onClick={onPickFolder} disabled={exporting}>
                <Icon icon={Folder01Icon} size={14} />
                <span className="cx-sheet-folder-path">{folder ?? t("Choose folder…")}</span>
              </button>
            </label>
            <label className="cx-sheet-field">
              <span>{t("Resolution")}</span>
              <select className="cx-field" value={res} onChange={(e) => setRes(Number(e.target.value))} disabled={exporting}>
                {resOpts.map((o, i) => (
                  <option key={`${o.w}x${o.h}`} value={i}>{o.label}</option>
                ))}
              </select>
            </label>
            <label className="cx-sheet-field">
              <span>{t("Frame rate")}</span>
              <select className="cx-field" value={fps} onChange={(e) => setFps(Number(e.target.value))} disabled={exporting}>
                {fpsOpts.map((f, i) => (
                  <option key={f} value={i}>{f} fps</option>
                ))}
              </select>
            </label>
            <label className="cx-sheet-field">
              <span>{t("Codec")}</span>
              <select className="cx-field" value={codec} onChange={(e) => setCodec(e.target.value)} disabled={exporting}>
                {CODECS.map((c) => (
                  <option key={c.id} value={c.id}>{c.label}</option>
                ))}
              </select>
            </label>
            <label className="cx-sheet-field">
              <span>{t("Bitrate (Mbps)")}</span>
              <input
                className="cx-field"
                value={bitrate}
                onChange={(e) => setBitrate(e.target.value.replace(/[^0-9.]/g, ""))}
                placeholder={t("Recommended: {mbps} Mbps", { mbps: recMbps })}
                inputMode="decimal"
                disabled={exporting}
              />
            </label>
            <label className="cx-sheet-field">
              <span>{t("Quality")}</span>
              <select className="cx-field" value={quality} onChange={(e) => setQuality(e.target.value)} disabled={exporting}>
                {QUALITIES.map((q) => (
                  <option key={q} value={q}>{t(QUALITY_LABEL[q])}</option>
                ))}
              </select>
            </label>
            <label className="cx-sheet-check">
              <input type="checkbox" checked={includeAnnotations} onChange={(e) => onIncludeAnnotations(e.target.checked)} disabled={exporting} />
              {t("Include annotations")}
            </label>
          </div>
          <div className="cx-sheet-facts">
            {facts} · {dur} · {tAny(CODECS.find((c) => c.id === codec)?.note ?? "")} · ~{estSize}
          </div>
          {exporting && (
            <div className="cx-sheet-progress">
              <div className="cx-sheet-progress-bar"><div style={{ width: `${pct}%` }} /></div>
              <span>{stageLabel} · {pct}%</span>
            </div>
          )}
          {done && outputPath && (
            <div className="cx-sheet-done">
              <span>{t("Exported to {path}", { path: outputPath })}</span>
              <Button size="sm" variant="ghost" onClick={() => onReveal(outputPath)}>{t("Reveal")}</Button>
              <Button size="sm" variant="ghost" onClick={onAgain}>{t("Again")}</Button>
            </div>
          )}
        </div>
        <div className="cx-sheet-foot">
          <Button variant="ghost" onClick={() => onOpenChange(false)} disabled={exporting}>{t("Cancel")}</Button>
          {exporting ? (
            <Button variant="secondary" onClick={onCancelExport}>{t("Cancel export")}</Button>
          ) : (
            <Button onClick={submit} disabled={!folder}>{t("Export")} · ~{estSize}</Button>
          )}
        </div>
      </div>
    </div>
  );
}
