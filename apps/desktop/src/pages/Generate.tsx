import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Alert01Icon, FolderOpenIcon, Image01Icon, RefreshIcon } from "@hugeicons/core-free-icons";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { NumberInput } from "@/components/ui/number-input";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Switch } from "@/components/ui/switch";
import { TextField } from "@/components/ui/text-field";
import { Icon } from "@/parts";
import { t } from "@/i18n";
import { errText, invoke, reveal } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import {
  COMFY_ASPECTS,
  COMFY_DEFAULT_CLIP_SECONDS,
  COMFY_DEFAULT_VARIANTS,
  comfyClipKey,
  comfyClipName,
  getState,
  setComfy,
  useApp,
  type ComfyClip,
  type ComfyScan,
  type ComfyStatus,
} from "@/lib/store";
import type { LastRun } from "@/lib/types";
import { Topbar } from "@/shell/Topbar";
import "./generate/generate.css";

const DEFAULT_COMFY_URL = "http://127.0.0.1:8188";

/// A live run whose last event is older than this may mean the event stream
/// dropped (window reload, backend restart) — surface a hint + poll status.
const STALE_AFTER_MS = 20_000;
/// While a run is live, re-check ComfyUI queue depth on this cadence so the
/// "busy" pill and a dead stream are noticed without the event channel.
const LIVE_POLL_MS = 5_000;

type ComfyStartResp = { run_id: string };

/// A running clip is the only one with live task progress.
const isLive = (s: ComfyClip["status"]) => s === "running" || s === "uploading" || s === "retrying";

/// Human status label for a clip row.
const clipStatusLabel = (s: ComfyClip["status"]): string => {
  switch (s) {
    case "queued": return t("Queued");
    case "uploading": return t("Uploading");
    case "running": return t("Running");
    case "retrying": return t("Retrying");
    case "done": return t("Done");
    case "error": return t("Failed");
  }
};

/// True while the run is still going (queued/running/cancelling), not terminal.
const runActive = (status: string | undefined) => status === "running" || status === "queued" || status === "cancelling";

export function Generate() {
  const comfy = useApp((s) => s.comfy);
  const settings = useApp((s) => s.settings);
  const [statusBusy, setStatusBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [scanError, setScanError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);

  const run = comfy.run;
  const running = run != null && runActive(run.status);
  const canStart =
    comfy.episodeDir.trim() !== "" &&
    comfy.status?.ok === true &&
    (comfy.scan?.pairs.length ?? 0) > 0 &&
    !running &&
    !starting;
  const doneCount = run ? run.done : 0;
  const allDone = run != null && !runActive(run.status) && run.status !== "error" && run.status !== "cancelled" && run.total > 0 && doneCount >= run.total;

  // Ask the backend for the previous run persisted in the out dir. If the
  // command doesn't exist yet (older binary) or reports ok:false, hide the
  // banner silently — no toast, no console error.
  const loadLastRun = useCallback(async (outDir: string) => {
    if (!outDir.trim()) {
      setComfy({ lastRun: null });
      return;
    }
    try {
      const r = await invoke<{ ok: boolean; run: LastRun | null }>("comfyui_last_run", { outDir });
      setComfy({ lastRun: r?.ok && r.run ? r.run : null, lastRunChecked: true });
    } catch {
      setComfy({ lastRun: null, lastRunChecked: true });
    }
  }, []);

  const refreshStatus = useCallback(async () => {
    setStatusBusy(true);
    try {
      const st = await invoke<ComfyStatus>("comfyui_status");
      setComfy({ status: st });
    } catch (e) {
      setComfy({ status: { ok: false, url: settings?.comfyuiUrl || DEFAULT_COMFY_URL, queue_running: 0, queue_pending: 0, error: errText(e) } });
    } finally {
      setStatusBusy(false);
    }
  }, [settings?.comfyuiUrl]);

  // Status on mount (backend reachability + queue depth for the status bar).
  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  // While a run is live, poll the queue so a dropped event stream (window
  // reload, backend hiccup) still surfaces as a stale hint + fresh status.
  // Polls don't touch the run state; the run events own that.
  useEffect(() => {
    if (!runActive(run?.status)) return;
    const id = setInterval(() => void refreshStatus(), LIVE_POLL_MS);
    return () => clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runActive(run?.status), refreshStatus]);

  // Stale watchdog: re-render every few seconds so the "still running?" hint
  // appears when no event has arrived for a while, without a manual reload.
  const [, forceTick] = useState(0);
  useEffect(() => {
    if (!runActive(run?.status)) return;
    const id = setInterval(() => forceTick((n) => n + 1), 5000);
    return () => clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runActive(run?.status), run?.id]);
  const stale = runActive(run?.status) && run ? Date.now() - run.updatedAt > STALE_AFTER_MS : false;

  const chooseFolder = useCallback(async () => {
    try {
      const dir = await invoke<string | null>("pick_folder", { title: t("Choose the episode folder") });
      if (!dir) return;
      setComfy({ episodeDir: dir, scan: null });
      setScanError(null);
      // Scan right away so the prompts file and pair list show without a second click.
      setScanning(true);
      try {
        const s = await invoke<ComfyScan>("comfyui_scan", { episodeDir: dir, outDir: comfy.outDir.trim() || null, variants: comfy.variants, startFrame: comfy.startFrame });
        if (!comfy.outDir.trim()) setComfy({ scan: s, outDir: s.outDir });
        else setComfy({ scan: s });
        void loadLastRun(s.outDir);
      } catch (e) {
        setScanError(errText(e));
      } finally {
        setScanning(false);
      }
    } catch (e) {
      notify(t("Couldn't pick a folder"), errText(e));
    }
  }, [comfy.outDir, comfy.variants, comfy.startFrame, loadLastRun]);

  const scan = useCallback(async () => {
    const ep = comfy.episodeDir.trim();
    if (!ep) return;
    setScanning(true);
    setScanError(null);
    try {
      const out = comfy.outDir.trim();
      const s = await invoke<ComfyScan>("comfyui_scan", { episodeDir: ep, outDir: out || null, variants: comfy.variants, startFrame: comfy.startFrame });
      // First scan defaults the out dir to what the backend resolved.
      if (!out) setComfy({ scan: s, outDir: s.outDir });
      else setComfy({ scan: s });
      void loadLastRun(s.outDir);
    } catch (e) {
      setScanError(errText(e));
      setComfy({ scan: null });
    } finally {
      setScanning(false);
    }
  }, [comfy.episodeDir, comfy.outDir, comfy.variants, comfy.startFrame, loadLastRun]);

  const onStart = useCallback(async () => {
    if (!canStart) return;
    setStarting(true);
    try {
      const resp = await invoke<ComfyStartResp>("comfyui_start", {
        episodeDir: comfy.episodeDir.trim(),
        outDir: comfy.outDir.trim() || null,
        variants: comfy.variants,
        clipSeconds: comfy.clipSeconds,
        turbo: comfy.turbo,
        aspect: comfy.aspect,
        seedMax: comfy.seedMax,
        startFrame: comfy.startFrame,
      });
      // The first run event can arrive before this returns (fast local backend).
      // Only seed a placeholder if nothing has been folded for this id yet —
      // otherwise keep the event's note/total/clips.
      const cur = getState().comfy.run;
      if (!cur || cur.id !== resp.run_id) {
        setComfy({ run: { id: resp.run_id, status: "running", done: 0, total: 0, note: null, updatedAt: Date.now(), clips: {} } });
      }    } catch (e) {
      notify(t("Couldn't start the run"), errText(e));
    } finally {
      setStarting(false);
    }
  }, [canStart, comfy]);

  const onCancel = useCallback(async () => {
    if (!run || !runActive(run.status)) return;
    // Mark it cancelling right away so the button reads "Cancelling…" even if
    // the run is stuck in the "waiting for queue" phase (no clip events yet).
    setComfy({ run: { ...run, status: "cancelling", updatedAt: Date.now() } });
    try {
      await invoke("comfyui_cancel", { runId: run.id });
    } catch (e) {
      notify(t("Couldn't cancel the run"), errText(e));
      // Undo the optimistic "cancelling" if the backend rejected it.
      setComfy({ run: { ...run } });
    }
  }, [run]);

  // Ordered clip rows: by first→last, then variant.
  const rows = useMemo(() => {
    if (!run) return [];
    return Object.values(run.clips).sort((a, b) =>
      a.first === b.first ? (a.last === b.last ? a.variant - b.variant : a.last.localeCompare(b.last)) : a.first.localeCompare(b.first),
    );
  }, [run]);

  const status = comfy.status;
  const missingPrompts = comfy.scan ? comfy.scan.pairs.filter((p) => !p.hasPrompt).length : 0;
  // Failed-clip summary for the run header: the backend's failed count (when
  // present) plus the last unique error strings. Errors are deduped, newest last.
  const failedCount = run?.failed ?? 0;
  const runErrors = useMemo(() => {
    const list = run?.errors;
    if (!list || list.length === 0) return [];
    return [...new Set(list.filter(Boolean))].slice(-3);
  }, [run?.errors]);
  const lastRun = comfy.lastRun;

  return (
    <main className="cp-main solo">
      <div className="cp-col cp-page">
        <Topbar
          title={t("Generate episode")}
          sub={t("Locally with ComfyUI, no cloud")}
          end={
            <div className="cp-gen-statusbar">
              <ComfyStatusPill status={status} busy={statusBusy} />
              <Button variant="secondary" size="sm" icon={<Icon icon={RefreshIcon} size={14} />} loading={statusBusy} onClick={() => void refreshStatus()}>
                {t("Refresh")}
              </Button>
            </div>
          }
        />
        <div className="cp-page-in">
          <div className="cp-gen">
            {status && !status.ok && (
              <div className="cp-pane cp-gen-card cp-gen-status" data-tone="err">
                <span className="cp-gen-label">
                  {t("ComfyUI not reachable at {url}", { url: status.url || settings?.comfyuiUrl || DEFAULT_COMFY_URL })}
                </span>
                <span className="cp-gen-meta">{t("Start the ComfyUI environment in D:\\tools\\Runner, then Refresh.")}</span>
                {status.error && <code>{status.error}</code>}
              </div>
            )}

            {/* Last run persisted in the out dir — shown once a scan resolved it. */}
            {lastRun && (
              <div className="cp-pane cp-gen-card cp-gen-lastrun">
                <div className="cp-gen-row">
                  <Badge
                    tone={lastRun.failed > 0 ? "warning" : lastRun.status === "done" ? "success" : "neutral"}
                    dot
                  >
                    {t("Last run")}
                  </Badge>
                  <span className="cp-gen-meta cp-gen-lastrun-sum">
                    {t("{done}/{total} · {failed} errors · {time}", {
                      done: lastRun.done,
                      total: lastRun.total,
                      failed: lastRun.failed,
                      time: shortAgo(lastRun.updated_at),
                    })}
                  </span>
                  <span className="cp-gen-lastrun-actions">
                    <Button variant="secondary" size="sm" onClick={() => void loadLastRun(comfy.outDir || comfy.scan?.outDir || "")}>
                      {t("Refresh")}
                    </Button>
                    <Button variant="ghost" size="sm" onClick={() => setComfy({ lastRun: null })}>
                      {t("Hide")}
                    </Button>
                  </span>
                </div>
                {lastRun.errors.length > 0 && (
                  <ul className="cp-gen-lastrun-errors">
                    {[...new Set(lastRun.errors.filter(Boolean))].slice(-3).map((err) => (
                      <li key={err}><code>{err}</code></li>
                    ))}
                  </ul>
                )}
              </div>
            )}

            {/* 1. Episode folder + prompts detection */}
            <div className="cp-pane cp-gen-card">
              <div className="cp-gen-episode">
                <TextField
                  label={t("Episode folder")}
                  placeholder={t("Folder with the frame PNGs and the prompts markdown")}
                  value={comfy.episodeDir}
                  onChange={(e) => setComfy({ episodeDir: e.target.value })}
                  prefix={<Icon icon={FolderOpenIcon} size={15} />}
                  hint={t("Frames are numbered PNGs; prompts are read from H3_prompts_*.md")}
                />
                <Button variant="secondary" icon={<Icon icon={FolderOpenIcon} size={15} />} onClick={() => void chooseFolder()}>
                  {t("Choose folder")}
                </Button>
              </div>
              {comfy.episodeDir.trim() !== "" && (
                <div className="cp-gen-row">
                  <Button variant="secondary" size="sm" loading={scanning} onClick={() => void scan()}>
                    {t("Scan folder")}
                  </Button>
                  {comfy.scan?.promptsFile ? (
                    <span className="cp-gen-meta cp-gen-promptpath" title={comfy.scan.promptsFile}>
                      {t("Prompts: {file}", { file: baseName(comfy.scan.promptsFile) })}
                    </span>
                  ) : (
                    <Badge tone="warning" icon={<Icon icon={Alert01Icon} size={12} />}>
                      {t("no prompts file found")}
                    </Badge>
                  )}
                </div>
              )}
              {scanError && (
                <div className="cp-gen-status" data-tone="err">
                  <span className="cp-gen-label">{t("Scan failed")}</span>
                  <code>{scanError}</code>
                </div>
              )}
            </div>

            {/* 2. Scan summary */}
            {comfy.scan && (
              <div className="cp-pane cp-gen-card">
                <div className="cp-gen-summary">
                  <Stat label={t("Frames")} value={comfy.scan.frames} />
                  <Stat label={t("Pairs")} value={comfy.scan.pairs.length} />
                  <Stat label={t("Done")} value={comfy.scan.done} tone="ok" />
                  <Stat label={t("To do")} value={comfy.scan.todo} />
                  {missingPrompts > 0 && <Stat label={t("Missing prompts")} value={missingPrompts} tone="warn" />}
                </div>
                {comfy.scan.pairs.length === 0 ? (
                  comfy.startFrame > 0 ? (
                    <div className="cp-gen-empty" role="status">
                      <span className="cp-gen-label">
                        {t("Start frame {n} is past the last frame").replace("{n}", String(comfy.startFrame))}
                      </span>
                      <span className="cp-gen-meta">
                        {t("Lower the start frame to include pairs, or set it to 0 to run from the top.")}
                      </span>
                    </div>
                  ) : (
                    <div className="cp-gen-empty" role="status">
                      <span className="cp-gen-label">{t("No frame pairs found")}</span>
                      <span className="cp-gen-meta">
                        {t("This folder has no numbered PNG frames to pair. Pick the folder that holds the episode frames.")}
                      </span>
                    </div>
                  )
                ) : comfy.scan.pairs.every((p) => !p.hasPrompt) ? (
                  <div className="cp-gen-empty" role="status">
                    <Badge tone="warning" icon={<Icon icon={Alert01Icon} size={12} />}>{t("no prompts file found")}</Badge>
                    <span className="cp-gen-meta">
                      {t("None of the pairs has a prompt — add an H3_prompts_*.md file before starting.")}
                    </span>
                  </div>
                ) : (
                  <div className="cp-gen-pairs" role="table" aria-label={t("Episode pairs")}>
                    {comfy.scan.pairs.map((p) => (
                      <div className="cp-gen-pair" role="row" key={`${p.first}-${p.last}`}>
                        <span className="cp-gen-pair-range" role="cell">
                          {p.first} <span className="cp-gen-pair-arrow">→</span> {p.last}
                        </span>
                        {p.hasPrompt ? (
                          <Badge tone="success" dot>{t("Prompt")}</Badge>
                        ) : (
                          <Badge tone="warning" dot>{t("No prompt")}</Badge>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* 3. Parameters */}
            <div className="cp-pane cp-gen-card">
              <div className="cp-gen-params">
                <NumberInput
                  size="sm"
                  label={t("Variants")}
                  value={comfy.variants}
                  min={1}
                  max={5}
                  step={1}
                  onValueChange={(v) => setComfy({ variants: Math.max(1, Math.min(5, v ?? COMFY_DEFAULT_VARIANTS)) })}
                />
                <NumberInput
                  size="sm"
                  label={t("Clip length")}
                  value={comfy.clipSeconds}
                  min={1}
                  max={30}
                  step={0.5}
                  unit="s"
                  formatOptions={{ maximumFractionDigits: 1 }}
                  onValueChange={(v) => setComfy({ clipSeconds: v ?? COMFY_DEFAULT_CLIP_SECONDS })}
                />
                <div className="cp-gen-field">
                  <span className="cp-gen-field-label">{t("Aspect ratio")}</span>
                  <SegmentedControl
                    size="sm"
                    fullWidth
                    value={comfy.aspect}
                    onChange={(v) => setComfy({ aspect: v as "9:16" | "16:9" })}
                    options={COMFY_ASPECTS.map((a) => ({ value: a, label: a }))}
                  />
                </div>
                <NumberInput
                  size="sm"
                  label={t("Start frame")}
                  value={comfy.startFrame}
                  min={0}
                  step={1}
                  hint={t("The run starts at this frame; earlier pairs are skipped")}
                  onValueChange={(v) => setComfy({ startFrame: Math.max(0, Math.floor(v ?? 0)) })}
                />
              </div>
              <div className="cp-gen-switchrow">
                <Switch
                  size="sm"
                  label={t("Turbo")}
                  description={t("Faster sampling; turn off for a slower, cleaner result")}
                  checked={comfy.turbo}
                  onChange={(e) => setComfy({ turbo: e.target.checked })}
                />
              </div>
              {Math.abs(comfy.clipSeconds - COMFY_DEFAULT_CLIP_SECONDS) > 1e-6 && (
                <div className="cp-gen-status" data-tone="warn">
                  <span className="cp-gen-meta">
                    {t("Other clip lengths recompile GPU kernels and may crash on this machine. 5.0 s is the safe default.")}
                  </span>
                </div>
              )}
              <div className="cp-gen-field">
                <span className="cp-gen-field-label">{t("Output folder")}</span>
                <TextField
                  size="sm"
                  value={comfy.outDir}
                  placeholder={comfy.episodeDir ? `${comfy.episodeDir}\\VIDEO_NEW` : t("Defaults to VIDEO_NEW in the episode folder")}
                  onChange={(e) => setComfy({ outDir: e.target.value })}
                />
              </div>
            </div>

            {/* 5. Start / Cancel + run progress */}
            <div className="cp-pane cp-gen-card">
              <div className="cp-gen-row">
                {running ? (
                  <Button
                    variant="destructive"
                    loading={run?.status === "cancelling"}
                    disabled={run?.status === "cancelling"}
                    onClick={() => void onCancel()}
                  >
                    {run?.status === "cancelling" ? t("Cancelling…") : t("Cancel run")}
                  </Button>
                ) : (
                  <Button onClick={() => void onStart()} loading={starting} disabled={!canStart}>
                    {t("Start run")}
                  </Button>
                )}
                {run && (
                  <span className="cp-gen-meta">
                    {t("{done} of {total} clips done", { done: run.done, total: run.total || rows.length })}
                  </span>
                )}
                {failedCount > 0 && (
                  <Badge tone="danger" dot>{t("{n} failed", { n: failedCount })}</Badge>
                )}
              </div>

              {/* Last few unique errors from the run, newest last. */}
              {runErrors.length > 0 && (
                <ul className="cp-gen-runerrors" aria-label={t("Recent errors")}>
                  {runErrors.map((err) => (
                    <li key={err}><code>{err}</code></li>
                  ))}
                </ul>
              )}

              {/* Why the Start button is off, in the order that matters. */}
              {!running && !canStart && (
                <span className="cp-gen-meta">
                  {comfy.status && !comfy.status.ok
                    ? t("Start a run once ComfyUI is reachable.")
                    : !comfy.episodeDir.trim()
                      ? t("Choose an episode folder to begin.")
                      : (comfy.scan?.pairs.length ?? 0) === 0
                        ? t("No frame pairs to render in this folder.")
                        : t("Scan the folder before starting.")}
                </span>
              )}

              {/* Waiting for ComfyUI's queue to drain (manual runs keep priority). */}
              {running && run?.note && (
                <div className="cp-gen-status" data-tone="warn">
                  <Badge tone="warning" dot live>{t("Waiting for ComfyUI queue")}</Badge>
                  <span className="cp-gen-meta">{run.note}</span>
                </div>
              )}

              {run && run.total > 0 && (
                <div className="cp-gen-runbar" aria-hidden="true">
                  <span
                    className="cp-gen-runbar-fill"
                    style={{ width: `${Math.round((run.done / run.total) * 100)}%` }}
                    data-status={run.status === "cancelling" ? "running" : run.status}
                  />
                </div>
              )}

              {stale && (
                <div className="cp-gen-status" data-tone="warn">
                  <span className="cp-gen-label">{t("No updates for a while")}</span>
                  <span className="cp-gen-meta">
                    {t("The event stream may have dropped. Refresh the status; the run keeps going in ComfyUI.")}
                  </span>
                  <Button variant="secondary" size="sm" loading={statusBusy} onClick={() => void refreshStatus()}>
                    {t("Refresh")}
                  </Button>
                </div>
              )}

              {run && run.status === "error" && (
                <div className="cp-gen-status" data-tone="err">
                  <span className="cp-gen-label">{t("The run stopped with an error")}</span>
                </div>
              )}
              {run && run.status === "cancelled" && (
                <div className="cp-gen-status">
                  <span className="cp-gen-label">{t("Run cancelled")}</span>
                </div>
              )}
              {allDone && (
                <div className="cp-gen-status">
                  <Badge tone="success" dot>{t("All clips done")}</Badge>
                </div>
              )}
              {rows.length > 0 && (
                <ul className="cp-gen-clips" aria-label={t("Clips")}>
                  {rows.map((c) => (
                    <ClipRow key={c.key} clip={c} outDir={comfy.outDir || comfy.scan?.outDir || ""} />
                  ))}
                </ul>
              )}
            </div>
          </div>
        </div>
      </div>
    </main>
  );
}

function ComfyStatusPill({ status, busy }: { status: ComfyStatus | null; busy: boolean }) {
  if (!status) return busy ? <Badge tone="neutral" dot>{t("Checking…")}</Badge> : null;
  if (!status.ok) return <Badge tone="danger" dot>{t("ComfyUI offline")}</Badge>;
  if (status.queue_pending > 0 || status.queue_running > 0) {
    return (
      <Badge tone="warning" dot live>
        {t("ComfyUI busy · {n} in queue", { n: status.queue_pending + status.queue_running })}
      </Badge>
    );
  }
  return <Badge tone="success" dot>{t("ComfyUI ready")}{status.version ? ` · ${status.version}` : ""}</Badge>;
}

function ClipRow({ clip, outDir }: { clip: ComfyClip; outDir: string }) {
  const name = comfyClipName(clip.first, clip.last, clip.variant);
  const tone =
    clip.status === "done" ? "success" : clip.status === "error" ? "danger" : clip.status === "retrying" ? "warning" : isLive(clip.status) ? "info" : "neutral";
  const pct = clip.progress && clip.progress.max > 0 ? Math.round((clip.progress.value / clip.progress.max) * 100) : 0;
  const path = outDir ? `${outDir.replace(/[\\/]+$/, "")}\\${name}` : name;
  return (
    <li className="cp-gen-clip" data-status={clip.status}>
      <div className="cp-gen-clip-head">
        <span className="cp-gen-clip-name">
          <Icon icon={Image01Icon} size={13} /> {name}
        </span>
        <Badge tone={tone} dot={!isLive(clip.status)} live={isLive(clip.status)}>
          {clipStatusLabel(clip.status)}
        </Badge>
      </div>
      {clip.status === "running" && clip.progress && (
        <div className="cp-gen-clip-progress">
          <div className="cp-gen-runbar" aria-hidden="true">
            <span className="cp-gen-runbar-fill" style={{ width: `${pct}%` }} />
          </div>
          <span className="cp-gen-meta">
            {clip.progress.value}/{clip.progress.max}
            {clip.progress.node ? ` · ${clip.progress.node}` : ""}
          </span>
        </div>
      )}
      <div className="cp-gen-clip-meta">
        {clip.attempt != null && clip.status === "retrying" && <span>{t("Attempt {n}", { n: clip.attempt })}</span>}
        {clip.seed != null && <span>{t("Seed {n}", { n: clip.seed })}</span>}
        {clip.status === "done" && (
          <Button variant="ghost" size="sm" onClick={() => void reveal(path)}>
            {t("Show in folder")}
          </Button>
        )}
      </div>
      {clip.error && <code className="cp-gen-clip-error">{clip.error}</code>}
    </li>
  );
}

function Stat({ label, value, tone }: { label: string; value: number; tone?: "ok" | "warn" }) {
  return (
    <div className="cp-gen-stat" data-tone={tone}>
      <span className="cp-gen-stat-value">{value}</span>
      <span className="cp-gen-stat-label">{label}</span>
    </div>
  );
}

function baseName(p: string): string {
  const m = p.match(/[^\\/]+$/);
  return m ? m[0] : p;
}

/// Short "time ago" for the last-run banner: "just now", "5 min ago", "2 h ago", "3 d ago".
function shortAgo(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return "—";
  const sec = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (sec < 60) return t("just now");
  const min = Math.round(sec / 60);
  if (min < 60) return t("{n} min ago", { n: min });
  const h = Math.round(min / 60);
  if (h < 48) return t("{n} h ago", { n: h });
  return t("{n} d ago", { n: Math.round(h / 24) });
}
