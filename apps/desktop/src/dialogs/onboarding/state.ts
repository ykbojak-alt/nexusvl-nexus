




import { useEffect, useSyncExternalStore } from "react";
import { N_, t, type Key } from "@/i18n";
import { errText, invoke } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { getPref, setPref } from "@/lib/prefs";
import { onEvent, useApp } from "@/lib/store";
import { getDialog, openDialog } from "@/shell/actions";

export type ItemKey = "dl" | "convert" | "ext" | "agent";
export type Ob = { items: Partial<Record<ItemKey, boolean>>; hidden: boolean };


export const ITEMS: { k: ItemKey; label: Key }[] = [
  { k: "dl", label: N_("Download your first video") },
  { k: "convert", label: N_("Convert a file") },
  { k: "ext", label: N_("Install the browser extension") },
  { k: "agent", label: N_("Connect an AI assistant") },
];


export type ExtStatus = { connected: boolean; lastSeen?: number | null; version?: string | null; browser?: string | null; host?: unknown };

type ObState = {
  ob: Ob;

  finishing: boolean;

  ext: ExtStatus | null;

  extWait: boolean;

  extErr: string;
};


function normalize(v: unknown): Ob {
  const o = (v && typeof v === "object" ? v : {}) as Partial<Ob>;
  const items = o.items && typeof o.items === "object" ? o.items : {};
  return { items: { ...items }, hidden: !!o.hidden };
}

let st: ObState = { ob: normalize(getPref("ob", null)), finishing: false, ext: null, extWait: false, extErr: "" };
const subs = new Set<() => void>();

function set(patch: Partial<ObState>) {
  st = { ...st, ...patch };
  subs.forEach((f) => f());
}
function setOb(ob: Ob) {
  setPref("ob", ob);
  set({ ob });
}
function subscribe(f: () => void) {
  subs.add(f);
  return () => {
    subs.delete(f);
  };
}


export function useOb<T>(sel: (s: ObState) => T): T {
  return useSyncExternalStore(subscribe, () => sel(st));
}

export const doneCount = (ob: Ob) => ITEMS.filter((i) => ob.items[i.k]).length;


export function markDone(k: ItemKey) {
  if (st.ob.items[k]) return;
  const ob = { ...st.ob, items: { ...st.ob.items, [k]: true } };
  const all = doneCount(ob) === ITEMS.length;
  setOb(ob);
  if (!all) return;
  set({ finishing: true });

  window.setTimeout(() => {
    set({ finishing: false });
    notify(t("Getting started is all done"), t("The list is now hidden. To see it again, click “Show again” under “Help” in Settings"));
  }, 1200);
}


export function hideChecklist() {
  setOb({ ...st.ob, hidden: true });
  notify(t("Closed Getting started"), t("To see it again, click “Show again” under “Help” in Settings"), {
    label: t("Undo"),
    run: () => setOb({ ...st.ob, hidden: false }),
  });
}


export function restartOnboarding() {
  setPref("onboarded", false);
  setOb({ ...st.ob, hidden: false });
  openDialog("onboarding");
}


export function markOnboarded() {
  setPref("onboarded", true);
}




export async function loadExt(): Promise<ExtStatus | null> {
  try {
    const x = await invoke<ExtStatus>("extension_status");
    set({ ext: x });
    if (x?.connected) markDone("ext");
    return x;
  } catch {
    return null;
  }
}

let waitTimer = 0;
let waitStart = 0;
function stopWait() {
  window.clearInterval(waitTimer);
  waitTimer = 0;
  set({ extWait: false });
}



export function installExtension(browser: string) {
  set({ extErr: "", extWait: true });
  if (!waitTimer) {
    waitStart = Date.now();
    waitTimer = window.setInterval(async () => {
      const x = await loadExt();
      if (x?.connected) {
        stopWait();
        if (getDialog() !== "onboarding") notify(t("Browser extension connected"), t("When you watch videos on the web, what you can download shows up on the left"));
      } else if (Date.now() - waitStart > 10 * 60_000) stopWait();
    }, 2000);
  }
  invoke("extension_install_help", { browser }).catch((e) => {
    stopWait();
    set({ extErr: errText(e) });
  });
}




export function useAutoTick() {
  const clients = useApp((s) => s.mcpClients);
  const extDone = useOb((s) => !!s.ob.items.ext);

  useEffect(() => onEvent("finished", () => markDone("dl")), []);
  useEffect(
    () =>
      onEvent("task", (ev) => {
        if (ev.task.kind === "convert" && ev.task.st === "ok") markDone("convert");
      }),
    [],
  );

  useEffect(() => {
    if (clients?.some((c) => c.connected || c.lastSeen)) markDone("agent");
  }, [clients]);

  useEffect(() => {
    if (extDone) return;
    loadExt();
    const timer = window.setInterval(() => !document.hidden && loadExt(), 15_000);
    return () => window.clearInterval(timer);
  }, [extDone]);
}
