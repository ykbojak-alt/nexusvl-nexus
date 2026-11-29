
import { useMemo } from "react";
import { decimal, N_, t, type Key } from "@/i18n";
import { errText, invoke } from "./bridge";
import { notify } from "./notify";
import { getState, loadDeps, setState, useApp } from "./store";
import type { TaskStatus } from "./types";

type WhisperModel = { value: string; label: string; full: string; model: string };


const approx = (mbs: number) => t("~{size}", { size: mbs >= 1000 ? decimal(mbs / 1000, 1) + " GB" : mbs + " MB" });


function entry(value: string, label: Key, fullMb: number, modelMb: number): WhisperModel {
  return {
    value,
    get label() {
      return t(label);
    },
    get full() {
      return approx(fullMb);
    },
    get model() {
      return approx(modelMb);
    },
  };
}


export const WHISPER_MODELS: WhisperModel[] = [
  entry("base", N_("Faster§legacy-fea66205"), 200, 145),
  entry("small", N_("Balanced"), 550, 480),
  entry("medium", N_("More accurate"), 1600, 1500),
  entry("large-v3", N_("Most accurate"), 3200, 3100),
];
export const modelInfo = (m: string) => WHISPER_MODELS.find((x) => x.value === m) ?? WHISPER_MODELS[1];

export type WhisperState = "checking" | "ready" | "need_model" | "need_install" | "installing";

export function useWhisper(): { state: WhisperState; model: string; task?: TaskStatus } {
  const deps = useApp((s) => s.deps);
  const busy = useApp((s) => s.setupBusy);
  const model = useApp((s) => s.settings?.whisperModel || "small");
  const tasks = useApp((s) => s.tasks);

  const task = useMemo(
    () =>
      Object.values(tasks)
        .filter((t) => t.kind === "setup")
        .sort((a, b) => b.id - a.id)[0],
    [tasks],
  );
  const w = deps?.find((d) => d.key === "whisper");
  const state: WhisperState = busy || task?.st === "run" ? "installing" : !deps ? "checking" : w?.ok && (w.models ?? []).includes(model) ? "ready" : w?.ok ? "need_model" : "need_install";
  return { state, model, task: state === "installing" ? task : undefined };
}


export async function installWhisper() {
  const st = getState();
  if (st.setupBusy) return;
  setState({ setupBusy: true }, true);
  try {
    await invoke("install_whisper", { model: st.settings?.whisperModel || "small" });
    notify(t("Speech to text is ready"), t("You can now create subtitles for videos that don't have them"));
  } catch (e) {
    notify(t("Couldn't install speech recognition"), errText(e));
  } finally {
    setState({ setupBusy: false }, true);
    await loadDeps();
  }
}
