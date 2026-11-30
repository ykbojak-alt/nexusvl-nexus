import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { TextArea } from "@/components/ui/text-area";
import { t } from "@/i18n";
import { errText, fileSrc, invoke, reveal } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { setGen, useApp, type GenResult } from "@/lib/store";
import { Topbar } from "@/shell/Topbar";
import "./generate/generate.css";

const DEFAULT_MODEL = "t2v_1.3B";

const MODELS = [
  { value: "t2v_1.3B", label: "Wan 2.1 t2v 1.3B" },
  { value: "t2v", label: "Wan 2.1 t2v 14B" },
];

const RESOLUTIONS = [
  { value: "480x272", label: "480 × 272" },
  { value: "480x480", label: "480 × 480" },
  { value: "480x832", label: "480 × 832" },
  { value: "720x480", label: "720 × 480" },
];

// Descriptions are resolved per render (module-load t() would not pick up runtime language switches).
function modelOptions(): { value: string; label: string; description?: string }[] {
  return MODELS.map((m) => (m.value === "t2v" ? { ...m, description: t("Slow on 8 GB: about 8 minutes per clip") } : m));
}

function stepOptions(): { value: string; label: string; description?: string }[] {
  return [
    { value: "4", label: "4", description: t("Fastest") },
    { value: "8", label: "8" },
    { value: "12", label: "12", description: t("Balanced") },
    { value: "20", label: "20" },
  ];
}

const DURATIONS = [
  { value: "9", label: "0.5 s" },
  { value: "17", label: "1 s" },
  { value: "33", label: "2 s" },
  { value: "49", label: "3 s" },
  { value: "81", label: "5 s" },
];

/// Rough seconds to expect, from measured runs on an 8 GB card: 480x272/9f/4st = 8.7 s,
/// 480x480/17f/8st = 66.3 s. Cost scales with pixels × frames × steps, so a plain product
/// ratio is enough for a hint. The 14B model measured ~58x slower on the same clip.
function estimateSec(model: string, resolution: string, frames: number, steps: number): number {
  const [w, h] = resolution.split("x").map(Number);
  if (!w || !h) return 0;
  const baseline = 480 * 272 * 9 * 4;
  const base = (8.7 * (w * h * frames * steps)) / baseline;
  return Math.round(model === "t2v" ? base * 58 : base);
}

/// "under a minute" / "about 3 min" / "about 2 hours" — a hint, not a promise, so no seconds beyond 90.
function roughTime(sec: number): string {
  if (sec < 20) return t("under a minute");
  if (sec < 90) return t("about a minute");
  if (sec < 5400) return t("about {n} min", { n: Math.round(sec / 60) });
  return t("about {n} hours", { n: Math.round(sec / 3600) });
}

/// Turn the raw Rust/MCP error into a sentence the user can act on.
/// The substrings below are the literal texts WanGP returns — keep them in sync with
/// wgp.py / shared/api.py, an "insufficient" search will NOT match WanGP's "unsufficient" typo.
function friendlyError(raw: string): string {
  const s = raw.toLowerCase();
  // Another job is already running on this WanGP session (shared/api.py:994). Most common failure.
  if (s.includes("already has a generation in progress")) {
    return t("WanGP is busy with another generation. Wait for it to finish and try again.");
  }
  // Out of video memory — wgp.py:9214, note WanGP's own "unsufficient" spelling.
  if (s.includes("unsufficient vram") || s.includes("insufficient vram") || s.includes("out of memory") || s.includes("cuda out of memory") || s.includes("vram")) {
    return t("Not enough graphics memory. Lower the resolution or the duration, or pick the 1.3B model.");
  }
  if (s.includes("more than the") && s.includes("frames")) {
    return t("This model can't keep that many frames in memory. Choose a shorter duration.");
  }
  if (s.includes("exceeds this model") || s.includes("maximum resolution") || s.includes("resolution")) {
    return t("This resolution is too large for the selected model. Pick a smaller one.");
  }
  if (s.includes("unknown model") || s.includes("nothing was submitted")) {
    return t("That model isn't available in WanGP. Pick another one in the list.");
  }
  if (s.includes("превысила") || s.includes("exceeded") || s.includes("took too long")) {
    return t("Generation took too long and was stopped. Try a smaller model (1.3B) or a shorter prompt.");
  }
  if (s.includes("unknown setting") || s.includes("checkpoint availability") || s.includes("missing")) {
    return t("Model unavailable or invalid settings. Check the model and prompt.");
  }
  if (s.includes("not found") || s.includes("no such") || s.includes("not downloaded") || s.includes("не найден")) {
    return t("This model isn't downloaded yet. Pick another model or download it in WanGP.");
  }
  if (s.includes("no such file") || s.includes("wgp.py") || s.includes("failed to start") || s.includes("python")) {
    return t("Couldn't start WanGP. Check the WAN2 folder in Settings.");
  }
  if (s.includes("timeout") || s.includes("timed out")) {
    return t("Generation took too long and was stopped. Try a shorter prompt or a smaller model.");
  }
  if (s.includes("has encountered an error")) {
    return t("WanGP reported an error during generation. Check the WanGP window for details.");
  }
  return raw;
}

/// After this many seconds a normal run should have finished — switch the status to the "this is unusually long" hint.
const LONG_RUN_SEC = 150;

/// mm:ss from a duration in whole seconds.
function fmt(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

/// The "queued" line: a plain message when there is no ready file, with the job number when WanGP gave one.
function jobStatus(jobId?: string): string {
  return jobId ? t("Job {id} queued in WanGP", { id: jobId }) : t("Task submitted to WanGP");
}

export function Generate() {
  const settings = useApp((s) => s.settings);
  const gen = useApp((s) => s.gen);
  const [now, setNow] = useState(Date.now());
  const promptRef = useRef<HTMLTextAreaElement>(null);

  // Seed the model once, if the store has none yet (survives tab switches).
  useEffect(() => {
    if (!gen.model) setGen({ model: settings?.wangpModel || DEFAULT_MODEL });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Elapsed timer while a generation is running (backend is blocking, no intermediate status).
  useEffect(() => {
    if (!gen.busy) return;
    setNow(Date.now());
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [gen.busy]);

  const elapsedSec = gen.startedAt ? Math.max(0, Math.floor((now - gen.startedAt) / 1000)) : 0;
  const longRun = gen.busy && elapsedSec >= LONG_RUN_SEC;

  const run = async () => {
    const text = gen.prompt.trim();
    if (!text || gen.busy) return;
    setGen({ busy: true, error: null, result: null, startedAt: Date.now() });
    try {
      const r = await invoke<GenResult>("wangp_generate", {
        prompt: text,
        model: gen.model,
        resolution: gen.resolution,
        videoLength: gen.videoLength,
        numInferenceSteps: gen.numInferenceSteps,
        seed: gen.seed,
      });
      setGen({ result: r, busy: false });
      notify(t("Video generated"), r.path);
    } catch (e) {
      setGen({ error: friendlyError(errText(e)), busy: false });
    }
  };

  // An empty prompt isn't a hard block: the button stays live and nudges the field instead of sitting greyed out.
  const onGenerate = () => {
    if (gen.busy) return;
    if (!gen.prompt.trim()) {
      promptRef.current?.focus();
      return;
    }
    void run();
  };

  return (
    <main className="cp-main solo">
      <div className="cp-col cp-page">
        <Topbar title={t("Generate video")} sub={t("Locally with WanGP, no cloud")} />
        <div className="cp-page-in">
          <div className="cp-gen">
            <div className="cp-pane cp-gen-card">
              <TextArea
                ref={promptRef}
                label={t("What to generate")}
                placeholder={t("A red fox running through a snowy forest, cinematic light")}
                hint={!gen.prompt.trim() ? t("Describe the scene: what happens, the setting, the light") : undefined}
                minRows={3}
                maxRows={8}
                value={gen.prompt}
                onChange={(e) => setGen({ prompt: e.target.value })}
                onSubmitShortcut={run}
                disabled={gen.busy}
              />
              <div className="cp-gen-params">
                <Select
                  aria-label={t("Model")}
                  options={modelOptions()}
                  value={gen.model}
                  onChange={(v) => setGen({ model: v })}
                  hint={t("For 8 GB graphics cards, 1.3B is recommended")}
                />
                <Select
                  aria-label={t("Resolution")}
                  options={RESOLUTIONS}
                  value={gen.resolution}
                  onChange={(v) => setGen({ resolution: v })}
                />
                <Select
                  aria-label={t("Duration")}
                  options={DURATIONS}
                  value={String(gen.videoLength)}
                  onChange={(v) => setGen({ videoLength: Number(v) })}
                />
                <Select
                  aria-label={t("Steps")}
                  options={stepOptions()}
                  value={String(gen.numInferenceSteps)}
                  onChange={(v) => setGen({ numInferenceSteps: Number(v) })}
                />
              </div>
              <div className="cp-gen-row">
                <Button onClick={onGenerate} loading={gen.busy} disabled={gen.busy}>
                  {t("Generate")}
                </Button>
                <span className="cp-gen-meta" title={t("Rough estimate from measured runs on an 8 GB graphics card")}>
                  {roughTime(estimateSec(gen.model, gen.resolution, gen.videoLength, gen.numInferenceSteps))}
                </span>
              </div>
            </div>

            {gen.busy && (
              <div className="cp-pane cp-gen-card cp-gen-status" data-tone={longRun ? "warn" : undefined}>
                <Spinner size={16} />
                <span>{t("Generating… this can take a few minutes")}</span>
                <span className="cp-gen-meta">{t("Elapsed {time}", { time: fmt(elapsedSec) })}</span>
                <span className="cp-gen-meta">
                  {t("First run on an 8 GB graphics card can take up to 10 minutes while the model loads into memory. Subsequent runs are faster.")}
                </span>
                {longRun && (
                  <span className="cp-gen-meta">
                    {t("Generation is taking longer than usual. The 14B model runs on 8 GB cards by offloading to memory, which is much slower than 1.3B.")}
                  </span>
                )}
              </div>
            )}

            {gen.error && !gen.busy && (
              <div className="cp-pane cp-gen-card cp-gen-status" data-tone="err">
                <span className="cp-gen-label">{t("Generation failed")}</span>
                <code>{gen.error}</code>
              </div>
            )}

            {gen.result && !gen.busy && (
              <div className="cp-pane cp-gen-card">
                <span className="cp-gen-label">{t("Done")}</span>
                {gen.result.path ? (
                  <>
                    <video className="cp-gen-video" controls src={fileSrc(gen.result.path)} />
                    <code className="cp-gen-path">{gen.result.path}</code>
                    <Button variant="secondary" size="sm" onClick={() => reveal(gen.result!.path!)}>
                      {t("Show in folder")}
                    </Button>
                  </>
                ) : (
                  <span className="cp-gen-meta">{jobStatus(gen.result.job_id)}</span>
                )}
                {gen.result.credit && <span className="cp-gen-meta">{gen.result.credit}</span>}
              </div>
            )}
          </div>
        </div>
      </div>
    </main>
  );
}
