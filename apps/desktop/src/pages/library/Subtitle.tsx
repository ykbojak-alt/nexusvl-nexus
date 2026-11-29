



import { Settings02Icon } from "@hugeicons/core-free-icons";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Select } from "@/components/ui/select";
import { ShimmerText } from "@/components/ui/shimmer-loader";
import { Switch } from "@/components/ui/switch";
import { lang as uiLang, parseLang, t } from "@/i18n";
import { etaText } from "@/lib/format";
import { useDelayed } from "@/lib/hooks";
import { getPref, setPref } from "@/lib/prefs";
import { getState, loadDeps, useApp } from "@/lib/store";
import { installWhisper, modelInfo, useWhisper } from "@/lib/whisper";
import { Icon, ProgressBar } from "@/parts";
import { openDialog, openSettingsAt } from "@/shell/actions";
import { subtitle, useOp } from "./act";
import { useSubInfo } from "./data";
import { isVideo, SUB_FORMATS, subSteps, trackName, whisperLangs, type Asset, type SubMode, type SubResult, type Track, translateTarget } from "./model";
import { OpBlock, StopButton } from "./Steps";


function defaultTrack(L: Track[]): string {
  return (L.find((tk) => !tk.auto && /^zh/i.test(tk.code)) ?? L.find((tk) => !tk.auto) ?? L[0])?.code ?? "";
}

export function Subtitle({ a }: { a: Asset }) {
  const info = useSubInfo(a);
  const settings = useApp((s) => s.settings);
  const w = useWhisper();
  const op = useOp(a.id, "subtitle");
  const busy = op?.st === "run";

  const [modeChoice, setModeChoice] = useState<SubMode | null>(null);
  const [lang, setLang] = useState<Record<SubMode, string | null>>({ platform: null, whisper: "" });
  const [fmt, setFmtState] = useState<string>(() => getPref("subFmt", "SRT"));
  const [translate, setTranslate] = useState(false);
  const [burn, setBurn] = useState(false);


  useEffect(() => {
    if (!getState().deps) loadDeps();
  }, []);

  const slow = useDelayed(!info || info === "loading" || info === "err", 300);

  if (!info || info === "loading" || info === "err")
    return (
      <div className="lib-tool">
        <p className="lib-wait">{slow && <ShimmerText className="cp-wait">{t("Checking the site for subtitles…")}</ShimmerText>}</p>
      </div>
    );

  const tracks = info.tracks ?? [];
  const hasPlat = tracks.length > 0;

  const whisperOk = info.hasAudio && (info.whisper || w.state === "ready");
  if (!hasPlat && !info.hasAudio)
    return (
      <div className="lib-tool">
        <div className="lib-empty">
          <b>{t("No subtitles available")}</b>
          <span>{t("The site has no subtitles, and the file has no audio")}</span>
        </div>
      </div>
    );

  let mode: SubMode = modeChoice ?? (hasPlat ? "platform" : "whisper");
  if (mode === "platform" && !hasPlat) mode = "whisper";

  const whisperHint = info.err
    ? t("Couldn't get the site's subtitles. The speech can be transcribed on this computer, nothing is uploaded")
    : a.page || a.url
      ? t("This site doesn't provide subtitles. The speech can be transcribed on this computer, nothing is uploaded")
      : t("Local files don't have site subtitles. The speech can be transcribed on this computer, nothing is uploaded");

  const langs: [string, string][] = mode === "platform" ? tracks.map((tk) => [tk.code, trackName(tk)]) : whisperLangs();
  const curLang = mode === "platform" ? (lang.platform ?? defaultTrack(tracks)) : (lang.whisper ?? "");

  const curTrack = tracks.find((tk) => tk.code === curLang) ?? tracks[0];
  const trackLabel = curTrack ? curTrack.name.replace(/\uFF08\u81EA\u52A8\u751F\u6210\uFF09$/, "") : "";
  const llm = !!(settings?.llmBaseUrl?.trim() && settings?.llmModel?.trim());

  const sameLang = !!curLang && parseLang(curLang) === uiLang();
  const canTranslate = llm && !sameLang;
  const doTranslate = translate && canTranslate;
  const doBurn = burn && isVideo(a) && info.canBurn;
  const result = op?.st === "ok" ? (op.result as SubResult | undefined) : undefined;

  const start = () => {
    if (busy) return;
    const steps = subSteps(mode, trackLabel, fmt, doTranslate, doBurn);
    subtitle(a, { source: mode, language: curLang || null, format: fmt.toLowerCase(), translate_to: doTranslate ? translateTarget() : null }, doBurn, steps);
  };

  return (
    <div className="lib-tool">
      <SegmentedControl
        aria-label={t("Subtitle source")}
        size="sm"
        fullWidth
        value={mode}
        disabled={busy}
        onChange={(v) => setModeChoice(v as SubMode)}
        options={[
          { value: "platform", label: t("Site subtitles"), disabled: !hasPlat },
          { value: "whisper", label: t("Speech to text"), disabled: !info.hasAudio },
        ]}
      />
      {mode === "platform" ? (
        <p className="lib-hint">{!info.hasAudio ? t("Downloads the site's subtitles directly. It's fast") : t("Downloads the site's subtitles directly. It's fast. For better accuracy, switch to speech to text")}</p>
      ) : (
        <p className="lib-hint">{hasPlat ? t("Runs on this computer, nothing is uploaded. A bit slower than site subtitles") : whisperHint}</p>
      )}

      {mode === "whisper" && !whisperOk ? (
        <WhisperSetup />
      ) : (
        <>
          <div className="lib-two">
            <Select
              size="sm"
              label={mode === "platform" ? t("Subtitle language") : t("Spoken language")}
              value={curLang}
              disabled={busy}
              onChange={(v) => setLang((L) => ({ ...L, [mode]: v }))}
              options={langs.map(([v, l]) => ({ value: v, label: l }))}
            />
            <div className="lib-field">
              <span className="lib-flabel" id={`subfmt-${a.id}`}>
                {t("Export format")}
              </span>
              <SegmentedControl
                aria-labelledby={`subfmt-${a.id}`}
                size="sm"
                fullWidth
                value={fmt}
                disabled={busy}
                onChange={(v) => {
                  setFmtState(v);
                  setPref("subFmt", v);
                }}
                options={SUB_FORMATS.map((f) => ({ value: f, label: f }))}
              />
            </div>
          </div>
          <div className="lib-switches">
            <Switch
              placement="end"
              size="sm"
              label={t("Translate to English")}
              description={
                !llm ? (
                  <>
                    {t("Set up an AI model in Settings first")}{" "}
                    <button className="cp-link" onClick={() => openSettingsAt("ai")}>
                      {t("Open Settings§legacy-93112c23")}
                    </button>
                  </>
                ) : sameLang ? (
                  t("It's already in English")
                ) : (
                  t("Uses the AI model from Settings")
                )
              }
              checked={doTranslate}
              disabled={!canTranslate || busy}
              onChange={(e) => setTranslate(e.target.checked)}
            />
            {isVideo(a) && (
              <Switch
                placement="end"
                size="sm"
                label={t("Burn in subtitles")}
                description={info.canBurn ? t("Saves a new video, the original stays as it is") : t("The current ffmpeg can't do this. It needs the full version")}
                checked={doBurn}
                disabled={!info.canBurn || busy}
                onChange={(e) => setBurn(e.target.checked)}
              />
            )}
          </div>
          <OpBlock op={op} />
          {result && <Preview r={result} />}
          <div className="lib-run">
            <StopButton a={a} k="subtitle" op={op} />
            <Button size="sm" className="cp-pill" loading={busy} onClick={start}>
              {busy ? (mode === "platform" ? t("Downloading") : t("Transcribing§legacy-dd662d11")) : mode === "platform" ? t("Download subtitles") : t("Create subtitles")}
            </Button>
          </div>
        </>
      )}
    </div>
  );
}


function Preview({ r }: { r: SubResult }) {
  const L = r.preview ?? [];
  return (
    <div className="cp-log lib-srt" aria-label={t("First lines of the subtitles")}>
      {L.length ? (
        L.map(([time, x], i) => (
          <div key={i}>
            <time className="num">{time}</time>
            <span>{x}</span>
          </div>
        ))
      ) : (
        <div>
          <time />
          <span>{t("No speech was detected")}</span>
        </div>
      )}
      {r.cues > L.length && <p className="more">{t("{n} lines in total", { n: r.cues })}</p>}
    </div>
  );
}


function WhisperSetup() {
  const { state, model, task } = useWhisper();
  const m = modelInfo(model);
  const slow = useDelayed(state === "checking", 300);
  if (state === "checking") return <p className="lib-wait">{slow && <ShimmerText className="cp-wait">{t("Checking whether speech to text is installed…")}</ShimmerText>}</p>;
  if (state === "installing")
    return (
      <div className="lib-setup">
        <b>{t("Installing speech to text")}</b>
        <span>{task?.note || t("Preparing…")}</span>
        <div className="cp-tprog">
          <ProgressBar p={(task?.pct ?? 0) / 100} indeterminate={!task || task.pct <= 0} tick={900} label={t("Installing speech recognition")} />
          <span className="num">{etaText(task?.eta) || `${Math.round(task?.pct ?? 0)}%`}</span>
        </div>
      </div>
    );

  return (
    <div className="lib-setup">
      <b>{state === "need_model" ? t("The “{model}” recognition model is still needed", { model: m.label }) : t("Install speech to text first")}</b>
      <span>{state === "need_model" ? t("Downloads {size}. Then you can create subtitles for videos that don't have them", { size: m.model }) : t("Runs on this computer, nothing is uploaded. The first setup downloads {size}", { size: m.full })}</span>
      <div className="acts">
        <Button size="sm" className="cp-pill" onClick={installWhisper}>
          {state === "need_model" ? t("Download model") : t("Install§legacy-e8f88f51")}
        </Button>
        <Button size="sm" variant="ghost" icon={<Icon icon={Settings02Icon} size={14} />} onClick={() => openDialog("settings")}>
          {t("Choose another model")}
        </Button>
      </div>
    </div>
  );
}
