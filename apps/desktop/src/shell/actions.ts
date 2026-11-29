
import { useSyncExternalStore } from "react";
import { t, tAny } from "@/i18n";
import { copyText, errText, invoke } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { go } from "@/lib/route";
import { addJob, getState, isActive, onEvent, takeSniffed } from "@/lib/store";
import type { Job } from "@/lib/types";


export function queueAhead(j: Job, jobs: Record<number, Job> = getState().jobs): number {
  if (j.state !== "queue" || j.boost) return 0;
  return Object.values(jobs).filter((x) => x.id !== j.id && isActive(x) && !x.choose && !x.boost && x.state !== "pause" && x.pri < j.pri).length;
}


export async function downloadSniffed(url: string) {
  const s = takeSniffed(url);
  if (!s) return;
  try {
    const j = await addJob({ url: s.url, from_sniff: true, origin: "extension", page_url: s.page_url || null, page_title: s.page_title || null, headers: s.headers || {} });
    go("downloads", { t: j.id });
    const ahead = queueAhead(j);
    notify(t("Added to downloads"), ahead ? t("{n} downloads are ahead of it. To get it first, click “Start now”.", { n: ahead }) : s.t);
  } catch (e) {
    notify(t("Couldn't start the download"), errText(e));
  }
}


export type DialogName = "settings" | "onboarding" | null;
let dialog: DialogName = null;
const subs = new Set<() => void>();
export const getDialog = () => dialog;
export function subscribeDialog(f: () => void) {
  subs.add(f);
  return () => {
    subs.delete(f);
  };
}
export function openDialog(d: DialogName) {
  dialog = d;
  subs.forEach((f) => f());
}


let settingsAt: string | null = null;
export function openSettingsAt(section: "ai") {
  settingsAt = section;
  openDialog("settings");
}
export function takeSettingsAt(): string | null {
  const s = settingsAt;
  settingsAt = null;
  return s;
}


export function activeJobs() {
  return Object.values(getState().jobs)
    .filter(isActive)
    .sort((a, b) => a.pri - b.pri);
}


export function copyWithToast(text: string, title: string, desc?: string) {
  copyText(text)
    .then(() => notify(title, desc))
    .catch((e) => notify(t("Couldn't copy"), errText(e)));
}








let waiting: Record<number, "login" | "verify"> = {};
const waitSubs = new Set<() => void>();
const setWaiting = (w: Record<number, "login" | "verify">) => {
  waiting = w;
  waitSubs.forEach((f) => f());
};

export function useLoginWait() {
  return useSyncExternalStore(
    (f) => {
      waitSubs.add(f);
      return () => {
        waitSubs.delete(f);
      };
    },
    () => waiting,
  );
}

export function openLogin(job: Job, kind: "login" | "verify") {
  setWaiting({ ...waiting, [job.id]: kind });
  invoke("login_open", { url: job.url, jobId: job.id, kind }).catch((e) => {
    const { [job.id]: _gone, ...rest } = waiting;
    setWaiting(rest);
    notify(t("Couldn't open the sign-in window"), errText(e));
  });
}

export function cancelLogin(id: number) {
  const { [id]: _gone, ...rest } = waiting;
  setWaiting(rest);
  invoke("login_close", { jobId: id }).catch(() => undefined);
}


export function openSiteLogin(target: { site: string } | { url: string }): Promise<boolean> {
  return invoke("login_open", { ...target, kind: "login" }).then(
    () => true,
    (e) => {
      notify(t("Couldn't open the sign-in window"), errText(e));
      return false;
    },
  );
}

onEvent("login", (ev) => {
  if (ev.state === "open") {
    const next = { ...waiting };
    for (const id of ev.jobs) next[id] = ev.kind;
    setWaiting(next);
    return;
  }
  const next = { ...waiting };
  for (const id of ev.jobs) delete next[id];
  setWaiting(next);
  if (ev.state === "done") {

    const what = ev.how === "login" ? t("Signed in to {site}", { site: tAny(ev.name) }) : t("Verified§legacy-3a5c0e1e");
    notify(what, ev.retried > 0 ? t("{n} downloads are continuing", { n: ev.retried }) : t("Downloads from this site will use your sign-in from now on"));
  }
});


onEvent("notice", (ev) => {
  notify(ev.title, ev.text, undefined, { duration: 12000, id: ev.key });
});

onEvent("job", (ev) => {
  if (waiting[ev.job.id] && ev.job.state !== "failed") cancelWaitOnly(ev.job.id);
});
onEvent("job_removed", (ev) => {
  if (waiting[ev.id]) cancelWaitOnly(ev.id);
});
function cancelWaitOnly(id: number) {
  const { [id]: _gone, ...rest } = waiting;
  setWaiting(rest);
}




export function pickEntries(id: number, ids: string[]): Promise<void> {
  return invoke<unknown>("choose_entries", { id, ids }).then(() => undefined, (e) => void notify(t("Couldn't start the download"), errText(e)));
}
