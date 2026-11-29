import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { TextArea } from "@/components/ui/text-area";
import { t } from "@/i18n";
import { errText, invoke, reveal } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { useApp } from "@/lib/store";
import { Topbar } from "@/shell/Topbar";
import "./generate/generate.css";

type Result = { job_id: string; path?: string; media_id?: string; credit?: string };

const MODELS = [
  { value: "t2v_nexus_1.3B", label: "t2v_nexus_1.3B" },
  { value: "t2v_nexus_14B", label: "t2v_nexus_14B" },
];

export function Generate() {
  const settings = useApp((s) => s.settings);
  const [prompt, setPrompt] = useState("");
  const [model, setModel] = useState(() => settings?.wangpModel ?? "t2v_nexus_1.3B");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<Result | null>(null);

  const run = async () => {
    const text = prompt.trim();
    if (!text || busy) return;
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      const r = await invoke<Result>("wangp_generate", { prompt: text, model });
      setResult(r);
      notify(t("Video generated"), r.path);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <main className="cp-main solo">
      <div className="cp-col cp-page">
        <Topbar title={t("Generate video")} sub={t("Locally with WanGP, no cloud")} />
        <div className="cp-page-in">
          <div className="cp-gen">
            <div className="cp-pane cp-gen-card">
              <TextArea
                label={t("What to generate")}
                placeholder={t("A red fox running through a snowy forest, cinematic light")}
                minRows={3}
                maxRows={8}
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                onSubmitShortcut={run}
                disabled={busy}
              />
              <div className="cp-gen-row">
                <Select aria-label={t("Model")} options={MODELS} value={model} onChange={(v) => setModel(v)} />
                <Button onClick={run} loading={busy} disabled={!prompt.trim() || busy}>
                  {t("Generate")}
                </Button>
              </div>
            </div>

            {busy && (
              <div className="cp-pane cp-gen-card cp-gen-status">
                <Spinner size={16} />
                <span>{t("Generating… this can take a few minutes")}</span>
              </div>
            )}

            {error && !busy && (
              <div className="cp-pane cp-gen-card cp-gen-status" data-tone="err">
                <span className="cp-gen-label">{t("Generation failed")}</span>
                <code>{error}</code>
              </div>
            )}

            {result && !busy && (
              <div className="cp-pane cp-gen-card">
                <span className="cp-gen-label">{t("Done")}</span>
                {result.path ? (
                  <>
                    <code className="cp-gen-path">{result.path}</code>
                    <Button variant="secondary" size="sm" onClick={() => reveal(result.path!)}>
                      {t("Show in folder")}
                    </Button>
                  </>
                ) : (
                  <span className="cp-gen-meta">{t("Job {id} queued in WanGP", { id: result.job_id })}</span>
                )}
                {result.credit && <span className="cp-gen-meta">{result.credit}</span>}
              </div>
            )}
          </div>
        </div>
      </div>
    </main>
  );
}
