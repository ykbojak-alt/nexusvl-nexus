

import { useSyncExternalStore } from "react";
import { loadLang, parseLang, setLang, loadAndSetLang, t, type Lang } from "@/i18n";
import { errText, invoke, listenComfy, listenEvents } from "./bridge";
import type { AddRequest, AppUpdateStatus, Boot, CallRecord, ComfyEvent, LastRun, NexusVLEvent, Category, DepStatus, Job, McpClient, Preset, Settings, Sniffed, TaskStatus } from "./types";
import { notify } from "./notify";

export type ComfyStatus = { ok: boolean; url?: string | null; version?: string | null; queue_running: number; queue_pending: number; error?: string | null };
export type ComfyPair = { first: string; last: string; hasPrompt: boolean };
export type ComfyScan = { frames: number; pairs: ComfyPair[]; promptsFile?: string | null; outDir: string; done: number; todo: number };
export type ComfyClip = {
  key: string;
  first: string;
  last: string;
  variant: number;
  status: "queued" | "uploading" | "running" | "retrying" | "done" | "error";
  progress?: { value: number; max: number; node?: string | null };
  attempt?: number;
  seed?: number;
  error?: string | null;
};
export type ComfyRun = {
  id: string;
  status: string;
  done: number;
  total: number;
  note?: string | null;
  failed?: number;
  errors?: string[];
  updatedAt: number;
  clips: Record<string, ComfyClip>;
};
export type ComfyParams = {
  episodeDir: string;
  outDir: string;
  variants: number;
  clipSeconds: number;
  turbo: boolean;
  aspect: "9:16" | "16:9";
  seedMax: number | null;
  /** First frame the run starts at; pairs starting earlier are skipped. 0 = from the top. */
  startFrame: number;
};
export type ComfyState = ComfyParams & {
  status: ComfyStatus | null;
  scan: ComfyScan | null;
  run: ComfyRun | null;
  /** The previous run persisted in the out dir (comfyui_last_run), shown as a banner. */
  lastRun: LastRun | null;
  /** Set once a last-run query failed or the command is missing, so we don't retry noisily. */
  lastRunChecked: boolean;
};

export const COMFY_ASPECTS = ["9:16", "16:9"] as const;
export const COMFY_DEFAULT_VARIANTS = 3;
export const COMFY_DEFAULT_CLIP_SECONDS = 5;

/** The clip file name the runner writes: 001-002_v1.mp4 (variant is 1-based, zero-padded frame stems). */
export function comfyClipName(first: string, last: string, variant: number): string {
  const stem = (n: string) => n.replace(/\.png$/i, "").padStart(3, "0");
  return `${stem(first)}-${stem(last)}_v${variant}.mp4`;
}

export const comfyClipKey = (first: string, last: string, variant: number) => `${first}|${last}|${variant}`;

export type AppState = {

  deps: DepStatus[] | null;

  setupBusy: boolean;

  ready: boolean;

  offline: string | null;
  settings: Settings | null;
  jobs: Record<number, Job>;
  sniffed: Sniffed[];
  presets: Preset[];
  libraryCount: number;

  categories: Category[];

  uncategorized: number;

  libCat: string;
  tools: Boot["tools"];
  calls: CallRecord[];
  mcpCommand: unknown;

  mcpClients: McpClient[] | null;

  tasks: Record<number, TaskStatus>;

  lang: Lang;

  appUpdate: AppUpdateStatus | null;

  comfy: ComfyState;
};

let state: AppState = {
  deps: null,
  setupBusy: false,
  ready: false,
  offline: null,
  settings: null,
  jobs: {},
  sniffed: [],
  presets: [],
  libraryCount: 0,
  categories: [],
  uncategorized: 0,
  libCat: "",
  tools: [],
  calls: [],
  mcpCommand: null,
  mcpClients: null,
  tasks: {},
  lang: "en",
  appUpdate: null,
  comfy: {
    episodeDir: "",
    outDir: "",
    variants: COMFY_DEFAULT_VARIANTS,
    clipSeconds: COMFY_DEFAULT_CLIP_SECONDS,
    turbo: true,
    aspect: "9:16",
    seedMax: null,
    startFrame: 0,
    status: null,
    scan: null,
    run: null,
    lastRun: null,
    lastRunChecked: false,
  },
};

const subs = new Set<() => void>();
let pending: { raf: number; timer: number } | null = null;

function flush() {
  if (!pending) return;
  cancelAnimationFrame(pending.raf);
  clearTimeout(pending.timer);
  pending = null;
  subs.forEach((f) => f());
}


export function setState(patch: Partial<AppState> | ((s: AppState) => Partial<AppState>), now = false) {
  state = { ...state, ...(typeof patch === "function" ? patch(state) : patch) };
  if (now) {
    pending ??= { raf: 0, timer: 0 };
    flush();
    return;
  }
  if (pending) return;

  pending = { raf: requestAnimationFrame(flush), timer: window.setTimeout(flush, 200) };
}

export const getState = () => state;

function subscribe(f: () => void) {
  subs.add(f);
  return () => {
    subs.delete(f);
  };
}


export function useApp<T>(sel: (s: AppState) => T): T {
  return useSyncExternalStore(subscribe, () => sel(state));
}



type Handler = (ev: NexusVLEvent) => void;
const bus = new Map<string, Set<Handler>>();

export function onEvent<K extends NexusVLEvent["type"]>(type: K, fn: (ev: Extract<NexusVLEvent, { type: K }>) => void): () => void {
  const set = bus.get(type) ?? new Set<Handler>();
  bus.set(type, set);
  set.add(fn as Handler);
  return () => {
    set.delete(fn as Handler);
  };
}

function handle(ev: NexusVLEvent) {
  switch (ev.type) {
    case "job":
      setState((s) => ({ jobs: { ...s.jobs, [ev.job.id]: ev.job } }));
      break;
    case "job_removed":
      setState((s) => {
        const jobs = { ...s.jobs };
        delete jobs[ev.id];
        return { jobs };
      });
      break;
    case "settings":
      setState({ settings: ev.settings });
      switchLang(effectiveLang(ev.settings));
      applyTheme(ev.settings);
      break;
    case "sniffed":
      setState((s) => ({ sniffed: [ev.item, ...s.sniffed.filter((x) => x.url !== ev.item.url)].slice(0, 50) }));
      break;
    case "library":
      invoke<number>("library_count")
        .then((n) => setState({ libraryCount: n }))
        .catch(() => undefined);
      loadCategories();
      break;
    case "agent_call":

      setState((s) => {
        const k = s.calls.findIndex((c) => c.id === ev.call.id);
        if (k < 0) return { calls: [ev.call, ...s.calls].slice(0, 200) };
        const calls = s.calls.slice();
        calls[k] = { ...ev.call, at: s.calls[k].at };
        return { calls };
      });
      break;
    case "task":
      setState((s) => ({ tasks: { ...s.tasks, [ev.task.id]: ev.task } }));
      break;
    case "app_update":
      setState({ appUpdate: ev.status });
      break;
  }
  bus.get(ev.type)?.forEach((f) => {
    try {
      f(ev);
    } catch (e) {
      console.error(e);
    }
  });
}

/** Fold one `nexusvl://comfy` event into the comfy run state. */
function handleComfy(ev: ComfyEvent) {
  setState((s) => {
    const prev = s.comfy;
    if (ev.type === "run") {
      const run = prev.run && prev.run.id === ev.run_id
        ? { ...prev.run, status: ev.status, done: ev.done, total: ev.total, note: ev.note ?? prev.run.note ?? null, failed: ev.failed ?? prev.run.failed, errors: ev.errors ?? prev.run.errors, updatedAt: Date.now() }
        : { id: ev.run_id, status: ev.status, done: ev.done, total: ev.total, note: ev.note ?? null, failed: ev.failed, errors: ev.errors, updatedAt: Date.now(), clips: prev.run?.clips ?? {} };
      return { comfy: { ...prev, run } };
    }
    // clip
    const base: ComfyRun = prev.run && prev.run.id === ev.run_id
      ? prev.run
      : { id: ev.run_id, status: "running", done: 0, total: 0, note: null, updatedAt: Date.now(), clips: {} };
    const key = comfyClipKey(ev.first, ev.last, ev.variant);
    const existing = base.clips[key];
    const clip: ComfyClip = {
      key,
      first: ev.first,
      last: ev.last,
      variant: ev.variant,
      status: ev.status,
      progress: ev.progress ?? (ev.status === "running" ? existing?.progress : undefined),
      attempt: ev.attempt ?? existing?.attempt,
      seed: ev.seed ?? existing?.seed,
      error: ev.error ?? (ev.status === "error" ? existing?.error : null),
    };
    return { comfy: { ...prev, run: { ...base, updatedAt: Date.now(), clips: { ...base.clips, [key]: clip } } } };
  });
}



let catSeq = 0;

export function loadCategories(): Promise<void> {
  const seq = ++catSeq;
  return invoke<{ items: Category[]; none: number }>("library_categories")
    .then((r) => {
      if (seq === catSeq) setState({ categories: r.items, uncategorized: r.none });
    })
    .catch(() => undefined);
}




let systemLang: Lang | null = null;


export const getSystemLang = (): Lang => systemLang ?? parseLang(navigator.language) ?? "en";


export function effectiveLang(s: Settings | null): Lang {
  return parseLang(s?.language) ?? systemLang ?? parseLang(navigator.language) ?? "en";
}

/** Applies the theme to <html>: "light"/"dark" explicitly, empty = follow the system (remove the attribute) */
export function applyTheme(s: Settings | null): void {
  const t = s?.theme ?? "";
  const el = document.documentElement;
  if (t === "dark") el.setAttribute("data-theme", "dark");
  else if (t === "light") el.setAttribute("data-theme", "light");
  else el.removeAttribute("data-theme");
}

let langSeq = 0;

function switchLang(l: Lang) {
  const seq = ++langSeq;
  if (l === state.lang) return;
  loadLang(l)
    .then(() => {
      if (seq !== langSeq) return;
      setLang(l);
      setState({ lang: l }, true);
    })
    .catch((e) => console.error(e));
}



export async function boot() {
  listenEvents(handle);
  listenComfy(handleComfy);
  try {
    const b = await invoke<Boot>("boot");
    systemLang = parseLang(b.systemLang);

    applyTheme(b.settings);
    const l = parseLang(b.lang) ?? effectiveLang(b.settings);
    await loadAndSetLang(l).catch((e) => console.error(e));
    state = { ...state, lang: l };
    const jobs: Record<number, Job> = {};
    for (const j of b.jobs) jobs[j.id] = j;
    setState(
      (s) => ({
        ready: true,
        offline: null,
        settings: b.settings,

        jobs: { ...jobs, ...s.jobs },
        sniffed: b.sniffed,
        presets: b.presets,
        libraryCount: b.libraryCount,
        categories: b.categories ?? [],
        tools: b.tools,
        calls: b.calls,
        mcpCommand: b.mcpCommand,
      }),
      true,
    );

    loadCategories();
  } catch (e) {
    const l = effectiveLang(null);
    await loadAndSetLang(l).catch(() => undefined);
    setState({ ready: true, offline: errText(e), lang: l }, true);
  }
  pollMcp();
  setInterval(() => {
    if (!document.hidden) pollMcp();
  }, 30000);
  invoke<AppUpdateStatus>("app_update_status")
    .then((st) => setState({ appUpdate: st }))
    .catch(() => undefined);
}


export function pollMcp() {
  invoke<{ clients?: McpClient[] }>("mcp_status")
    .then((r) => {
      const next = r.clients ?? [];
      const prev = state.mcpClients;
      const key = (L: McpClient[] | null) => JSON.stringify((L ?? []).map((c) => [c.name, c.connected]));
      if (!prev || key(prev) !== key(next)) setState({ mcpClients: next });
    })
    .catch(() => undefined);
}


export function loadDeps(): Promise<void> {
  return invoke<DepStatus[]>("deps_status")
    .then((d) => setState({ deps: d }, true))
    .catch(() => undefined);
}




export function setSettings(patch: Partial<Settings>): Promise<void> {
  if (state.settings) setState({ settings: { ...state.settings, ...patch } as Settings }, true);
  if (patch.language !== undefined) switchLang(effectiveLang(state.settings));
  if (patch.theme !== undefined) applyTheme(state.settings);
  return invoke<Settings>("set_settings", { patch })
    .then((s) => setState({ settings: s }, true))
    .catch((e) => void notify(t("Settings weren't saved"), errText(e)));
}

export function setPresets(presets: Preset[]): Promise<void> {
  setState({ presets }, true);
  return invoke<void>("set_presets", { presets }).catch((e) => void notify(t("Presets weren't saved"), errText(e)));
}

export function setComfy(patch: Partial<ComfyState>) {
  setState((s) => ({ comfy: { ...s.comfy, ...patch } }));
}


export async function addJob(req: AddRequest): Promise<Job> {
  const j = await invoke<Job>("add_job", { req: { origin: "ui", ...req } });
  setState((s) => (s.jobs[j.id] ? {} : { jobs: { ...s.jobs, [j.id]: j } }), true);
  return state.jobs[j.id] ?? j;
}

export type JobAction = "toggle" | "pause" | "resume" | "now" | "up" | "down" | "cancel" | "remove" | "retry" | "segretry" | "pickgo";


export function jobAction(id: number, action: JobAction): Promise<boolean> {
  return invoke<void>("job_action", { id, action })
    .then(() => true)
    .catch((e) => {
      notify(t("Couldn't do that"), errText(e));
      return false;
    });
}

export function setVariant(id: number, idx: number): Promise<void> {
  return invoke<void>("set_variant", { id, idx }).catch((e) => void notify(t("Couldn't switch to this quality"), errText(e)));
}


export function takeSniffed(url: string): Sniffed | undefined {
  const s = state.sniffed.find((x) => x.url === url);
  setState((st) => ({ sniffed: st.sniffed.filter((x) => x.url !== url) }), true);
  invoke("take_sniffed", { url }).catch(() => undefined);
  return s;
}

export const isActive = (j: Job) => j.state === "run" || j.state === "queue" || j.state === "pause";
