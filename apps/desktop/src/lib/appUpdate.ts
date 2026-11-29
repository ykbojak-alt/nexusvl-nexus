


import { useSyncExternalStore } from "react";
import { t } from "@/i18n";
import { errText, invoke, openUrl } from "./bridge";
import { notify } from "./notify";
import { getState, isActive, setState } from "./store";
import type { AppUpdateStatus, Job } from "./types";

const RELEASES = "https://github.com/ykbojak-alt/nexusvl-nexus/releases";


export function newerVersion(a: string, b: string): boolean {
  const x = a.split(".").map((n) => parseInt(n, 10) || 0);
  const y = b.split(".").map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  return false;
}


export function releaseUrl(version?: string | null): string {
  return version ? `${RELEASES}/tag/v${version}` : `${RELEASES}/latest`;
}

export function openRelease(version?: string | null) {
  openUrl(releaseUrl(version)).catch((e) => notify(t("Couldn't open the page§legacy-e4385061"), errText(e)));
}


export function blockedText(b: AppUpdateStatus["blocked"]): string {
  switch (b) {
    case "dmg":
      return t("NexusVL can't update itself while it runs from the disk image. Drag it to the “Applications” folder first");
    case "translocated":
      return t("Drag NexusVL to the “Applications” folder and open it from there to get automatic updates");
    case "readonly":
      return t("NexusVL can't update itself because its folder isn't writable");
    case "no_pkexec":
      return t("NexusVL can't update itself because pkexec, which asks for your password, isn't installed");
    case "test":
      return t("No automatic updates with a test data folder");
    default:
      return t("This copy of NexusVL can't update itself");
  }
}

function apply(st: AppUpdateStatus) {
  setState({ appUpdate: st }, true);
  return st;
}


export async function checkUpdate() {
  try {
    const st = apply(await invoke<AppUpdateStatus>("app_update_check"));
    if (st.error?.step === "check" && st.state !== "downloading") notify(t("Couldn't check"), st.error.message);
    else if (!st.latest && st.state === "idle") notify(t("Already up to date"), `NexusVL ${st.current}`);
    else if (st.state === "available") notify(t("Version {version} is available", { version: st.latest ?? "" }), st.blocked ? blockedText(st.blocked) : undefined);
  } catch (e) {
    notify(t("Couldn't check"), errText(e));
  }
}


let restartWhenReady = false;


export async function downloadUpdate() {
  restartWhenReady = true;
  try {
    const st = apply(await invoke<AppUpdateStatus>("app_update_download"));

    if (st.state === "ready") onUpdateStatus(st);
    else if (st.state === "available" && st.error) {
      restartWhenReady = false;
      notify(t("Couldn't download"), st.error.message);
    } else if (st.state === "idle") {
      restartWhenReady = false;
      notify(t("Already up to date"), `NexusVL ${st.current}`);
    }
  } catch (e) {
    restartWhenReady = false;
    notify(t("Couldn't download"), errText(e));
  }
}


export function onUpdateStatus(st: AppUpdateStatus) {
  if (st.state === "ready" && restartWhenReady) {
    restartWhenReady = false;
    requestRestart();
  }
}




export function interrupted(jobs: Record<number, Job> = getState().jobs) {
  let downloads = 0;
  let recordings = 0;
  for (const j of Object.values(jobs)) {
    if (!isActive(j) || j.state === "pause") continue;
    const rec = j.state === "run" && j.phase === "dl" && !!j.rec && j.rec.until == null && !j.rec.stopping;
    if (rec) recordings++;
    else downloads++;
  }
  return { downloads, recordings };
}

let asking = false;
const subs = new Set<() => void>();
export const useRestartAsk = () =>
  useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
    () => asking,
  );
export function setRestartAsk(v: boolean) {
  asking = v;
  subs.forEach((f) => f());
}


export function requestRestart() {
  const { downloads, recordings } = interrupted();
  if (downloads || recordings) setRestartAsk(true);
  else void restartNow();
}


export async function restartNow(): Promise<void> {
  try {
    await invoke("app_update_restart");
  } catch (e) {
    notify(t("Couldn't update"), errText(e));
    throw e;
  }
}


let announced = false;
export function announceUpdated(st: AppUpdateStatus | null) {
  if (announced || !st?.updatedFrom) return;
  announced = true;
  notify(t("Updated to {version}", { version: st.current }), undefined, { label: t("See what's new"), run: () => openRelease(st.current) }, { duration: 8000 });
}
