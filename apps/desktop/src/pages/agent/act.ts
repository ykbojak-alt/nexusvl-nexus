



import { useEffect, useState, useSyncExternalStore } from "react";
import { t } from "@/i18n";
import { errText, invoke } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { go } from "@/lib/route";
import { getState, onEvent, setPresets, setSettings, setState } from "@/lib/store";
import type { McpClient, Preset, TaskStatus } from "@/lib/types";
import { openSiteLogin } from "@/shell/actions";
import { normTool, shortPath, STEP_OPTS, type AgentInfo, type AssetLite, type Client, type StepResult } from "./model";


function cell<T>(v: T) {
  const subs = new Set<() => void>();
  return {
    get: () => v,
    set(next: T) {
      v = next;
      subs.forEach((f) => f());
    },
    sub(f: () => void) {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
  };
}

/* ---------------- agent_info ---------------- */

const infoCell = cell<AgentInfo | null>(null);
let infoLoading = false;


export function useAgentInfo(): AgentInfo | null {
  const v = useSyncExternalStore(infoCell.sub, infoCell.get);
  useEffect(() => {
    if (infoCell.get() || infoLoading) return;
    infoLoading = true;
    invoke<AgentInfo>("agent_info")
      .then((i) => infoCell.set(i ?? {}))
      .catch((e) => notify(t("Couldn't load AI assistant settings"), errText(e)))
      .finally(() => (infoLoading = false));
  }, []);
  return v;
}


export function mcpCommandOf(info: AgentInfo | null): string {
  const boot = getState().mcpCommand;
  return info?.mcpCommand || (typeof boot === "string" && boot ? boot : "nexusvl");
}



const connKey = (L: McpClient[] | Client[] | null) => JSON.stringify((L ?? []).map((c) => [c.name, c.connected]));



export function useClients(): Client[] | null {
  const [clients, setClients] = useState<Client[] | null>(() => (getState().mcpClients as Client[] | null) ?? null);
  useEffect(() => {
    let alive = true;
    const load = () =>
      invoke<{ clients?: Client[] }>("mcp_status")
        .then((r) => {
          if (!alive) return;
          const next = r?.clients ?? [];
          setClients(next);
          if (connKey(getState().mcpClients) !== connKey(next)) setState({ mcpClients: next as McpClient[] });
        })
        .catch(() => undefined);
    load();
    const timer = setInterval(() => !document.hidden && load(), 10_000);
    let k = 0;
    const off = onEvent("agent_call", () => {
      clearTimeout(k);
      k = window.setTimeout(load, 400);
    });
    return () => {
      alive = false;
      clearInterval(timer);
      clearTimeout(k);
      off();
    };
  }, []);
  return clients;
}



export function setMcpOn(on: boolean) {
  setSettings({ mcpOn: on });
  if (on) notify(t("AI assistants can now use NexusVL"), t("Connected AI assistants will refresh their feature list automatically"));
  else notify(t("AI assistant access turned off"), t("AI assistants can't use NexusVL right now"));
}

export function setAdv(on: boolean) {
  setSettings({ adv: on });
  if (on) notify(t("Advanced mode is on"), t("You can turn it off here anytime"));
  else notify(t("Back to normal mode"), t("AI can only use safe defaults"));
}


export function setToolOn(name: string, on: boolean) {
  const off = (getState().settings?.toolsOff ?? []).filter((x) => normTool(x) !== normTool(name));
  if (!on) off.push(name);
  setSettings({ toolsOff: off });
}

export function exportSkill(info: AgentInfo | null) {
  invoke<string | null>("export_skill")
    .then((p) => p && notify(t("Skill exported"), shortPath(p, info)))
    .catch((e) => notify(t("Couldn't export"), errText(e)));
}




const known = new Map<string, boolean>(STEP_OPTS.map((s) => [s, true]));
const asking = new Set<string>();
const knownCell = cell(0);


export function useKnownSteps(steps: string[]): (s: string) => boolean | undefined {
  useSyncExternalStore(knownCell.sub, knownCell.get);
  const key = steps.join("\n");
  useEffect(() => {
    const todo = [...new Set(key.split("\n").map((s) => s.trim()))].filter((s) => s && !known.has(s) && !asking.has(s));
    if (!todo.length) return;
    todo.forEach((s) => asking.add(s));
    invoke<boolean[]>("preset_check", { preset: { name: "_", steps: todo, agent: false } })
      .then((ok) => {
        todo.forEach((s, i) => known.set(s, !!ok?.[i]));
        knownCell.set(knownCell.get() + 1);
      })
      .catch(() => undefined)
      .finally(() => todo.forEach((s) => asking.delete(s)));
  }, [key]);
  return (s: string) => known.get(s.trim());
}



export function savePresets(list: Preset[]) {
  return setPresets(list);
}


export function removePreset(name: string) {
  const list = getState().presets;
  const k = list.findIndex((p) => p.name === name);
  if (k < 0) return;
  const gone = list[k];
  savePresets(list.filter((_, i) => i !== k));
  dropTrial(name);
  notify(t("Deleted preset “{name}”", { name }), undefined, {
    label: t("Undo"),
    run: () => {
      const now = getState().presets;
      if (now.some((p) => p.name === name)) return;
      const next = now.slice();
      next.splice(Math.min(k, next.length), 0, gone);
      savePresets(next);
    },
  });
}

export function pickFolder(title: string): Promise<string | null> {
  return invoke<string | null>("pick_folder", { title }).catch((e) => {
    notify(t("Couldn't choose a folder"), errText(e));
    return null;
  });
}




export type Trial = { task: number | null; st: "run" | "ok" | "err"; err?: string; outputs?: number; assetId?: number | null; asset?: string; stopping?: boolean };

const trialCell = cell<Record<string, Trial>>({});

const stepCell = cell<Record<number, Record<number, StepResult>>>({});

const ended = new Map<number, TaskStatus>();

export const useTrials = () => useSyncExternalStore(trialCell.sub, trialCell.get);
export const useTrialSteps = () => useSyncExternalStore(stepCell.sub, stepCell.get);

function patchTrial(name: string, p: Partial<Trial> | null) {
  const all = { ...trialCell.get() };
  if (p === null) delete all[name];
  else if (all[name]) all[name] = { ...all[name], ...p };
  else return;
  trialCell.set(all);
}

export function dropTrial(name: string) {
  patchTrial(name, null);
}


export function renameTrial(from: string, to: string) {
  const all = { ...trialCell.get() };
  if (!all[from] || from === to) return;
  all[to] = all[from];
  delete all[from];
  trialCell.set(all);
}

export function startTrial(p: Preset, asset: AssetLite) {
  trialCell.set({ ...trialCell.get(), [p.name]: { task: null, st: "run", asset: asset.title } });
  invoke<{ task: number; assetId: number; title: string }>("preset_trial", { preset: p, assetId: asset.id })
    .then((r) => {
      patchTrial(p.name, { task: r.task });
      const end = ended.get(r.task);
      if (end) finish(p.name, end);
    })
    .catch((e) => {
      dropTrial(p.name);
      notify(t("Test run didn't start"), errText(e));
    });
}


export function cancelTrial(name: string) {
  const trial = trialCell.get()[name];
  if (!trial || trial.st !== "run" || trial.task == null || trial.stopping) return;
  patchTrial(name, { stopping: true });
  invoke<boolean>("task_cancel", { id: trial.task })
    .then((ok) => {

      if (!ok) patchTrial(name, { stopping: false });
    })
    .catch((e) => {
      patchTrial(name, { stopping: false });
      notify(t("Couldn't cancel"), errText(e));
    });
}

function finish(name: string, task: TaskStatus) {
  ended.delete(task.id);
  const r = (task.result ?? {}) as { outputs?: unknown[]; assetId?: number };
  const n = Array.isArray(r.outputs) ? r.outputs.length : 0;
  if (task.st === "cancel") {
    dropTrial(name);
    notify(t("Canceled test run “{name}”", { name }), t("Partly finished files were deleted"));
    return;
  }
  if (task.st === "ok") {
    patchTrial(name, { st: "ok", outputs: n, assetId: r.assetId ?? null });
    notify(
      t("Test run of “{name}” finished", { name }),
      n ? t("Made {n} files", { n }) : t("Every step finished"),
      n && r.assetId != null ? { label: t("View in Library§legacy-7dab074e"), run: () => go("library", { asset: r.assetId! }) } : undefined,
    );
  } else {

    patchTrial(name, { st: "err", err: task.err || t("Something went wrong") });
    notify(t("Test run of “{name}” didn't finish", { name }), task.err || t("Something went wrong"));
  }
}

onEvent("preset_step", (ev) => {
  const all = stepCell.get();
  stepCell.set({ ...all, [ev.task]: { ...all[ev.task], [ev.step.index]: ev.step } });
});

onEvent("task", (ev) => {
  const task = ev.task;
  if (task.kind !== "preset" || task.st === "run") return;
  const hit = Object.entries(trialCell.get()).find(([, x]) => x.task === task.id);
  if (hit) finish(hit[0], task);
  else ended.set(task.id, task);
});





export function loginForCall(a: { kind: "login" | "verify"; url: string }) {
  if (a.kind === "login") {
    void openSiteLogin({ url: a.url });
    return;
  }
  invoke("login_open", { url: a.url, kind: "verify" }).catch((e) => notify(t("Couldn't open the sign-in window"), errText(e)));
}


export function loadTrialAssets(): Promise<AssetLite[]> {
  return invoke<{ items?: AssetLite[] }>("library_query", { q: { limit: 40 } }).then((r) => (r?.items ?? []).filter((a) => a.exists && a.type !== "image"));
}
