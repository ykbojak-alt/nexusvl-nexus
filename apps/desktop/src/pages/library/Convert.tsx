


import { ArrowRight01Icon } from "@hugeicons/core-free-icons";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { t, tx } from "@/i18n";
import { home } from "@/lib/format";
import { getPref, setPref } from "@/lib/prefs";
import { FileIcon, Icon } from "@/parts";
import { clearOp, convert, showAsset, useOp } from "./act";
import { StopButton } from "./Steps";
import { defaultFmt, fileIconFmt, fmtOpts, isAudioFmt, isVideo, outPath, qualityOpts, resOpts, sameFormat, type Asset, type NewFile } from "./model";

export function Convert({ a }: { a: Asset }) {
  const opts = fmtOpts(a);

  const [fmt, setFmtState] = useState(() => {
    const f = getPref(`lfmt:${a.type}`, "");
    return opts.some((o) => o.value === f) && !sameFormat(a.fmt, f) ? f : defaultFmt(a);
  });
  const [res, setRes] = useState("");
  const [q, setQ] = useState("");
  const op = useOp(a.id, "convert");
  const busy = op?.st === "run" || op?.st === "queued";

  const shown = op && (busy || op.fmt === fmt) ? op : undefined;

  const target = busy && shown?.fmt ? shown.fmt : fmt;
  const audioOut = isVideo(a) && isAudioFmt(fmt);

  const setFmt = (f: string) => {
    setFmtState(f);
    setPref(`lfmt:${a.type}`, f);
    if (op && !busy) clearOp(a.id, "convert");
  };

  const cap =
    shown?.st === "queued" ? (
      t("Waiting to convert to {fmt}…", { fmt: target })
    ) : shown?.st === "run" ? (
      tx("Converting to {fmt} <b>{pct}%</b>", { fmt: target, pct: Math.round(shown.p), b: (s) => <b className="num">{s}</b> })
    ) : shown?.st === "ok" ? (
      <>
        {t("Converted to {fmt} and added to Library", { fmt })}
        {(shown.result as NewFile | undefined)?.assetId != null && (
          <button className="cp-link" onClick={() => showAsset((shown.result as NewFile).assetId)}>
            {t("View§legacy-db8db053")}
          </button>
        )}
      </>
    ) : shown?.st === "err" ? (
      <span className="lib-err">{shown.err || t("Couldn't convert")}</span>
    ) : sameFormat(a.fmt, fmt) ? (
      t("Already {fmt}, a copy will be saved", { fmt: a.fmt })
    ) : audioOut ? (
      t("Saves just the audio as {fmt}", { fmt })
    ) : (

      `${a.fmt} → ${fmt}`
    );

  return (
    <div className="lib-tool">
      <div className="cp-convert lib-xfer" data-st={shown?.st}>
        <FileIcon fmt={a.fmt || "FILE"} size="lg" />
        <span className="lib-xline" aria-hidden>
          <Icon icon={ArrowRight01Icon} size={16} className="arrow" />
          <span className="bar">
            <i style={{ clipPath: `inset(0 ${100 - (shown?.st === "ok" ? 100 : (shown?.p ?? 0))}% 0 0 round 99px)` }} />
          </span>
        </span>
        <FileIcon fmt={fileIconFmt(target)} size="lg" />
        <p className="lib-cap" aria-live="polite">
          {cap}
        </p>
      </div>
      <Select size="sm" label={t("Convert to")} value={fmt} disabled={busy} onChange={(v) => setFmt(v)} options={opts} />
      {isVideo(a) && !audioOut && (
        <div className="lib-two">
          <Select size="sm" label={t("Resolution")} value={res} disabled={busy} onChange={setRes} options={resOpts()} />
          <Select size="sm" label={t("Quality§legacy-77ccdb7b")} value={q} disabled={busy} onChange={setQ} options={qualityOpts()} />
        </div>
      )}
      <p className="lib-out">{tx("Saves to {path}", { path: <span className="mono">{home(outPath(a, fmt))}</span> })}</p>
      <div className="lib-run">
        <StopButton a={a} k="convert" op={op} />
        <Button size="sm" className="cp-pill" loading={busy} onClick={() => !busy && convert(a, fmt, res ? Number(res) : null, q || null)}>
          {shown?.st === "queued" ? t("Queued§legacy-d6f766f2") : busy ? t("Converting") : shown?.st === "ok" ? t("Convert again") : t("Convert§legacy-f75c001f")}
        </Button>
      </div>
    </div>
  );
}
