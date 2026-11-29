

import { useCallback, useEffect, useState } from "react";
import { N_, t } from "@/i18n";
import { copyText, errText, invoke, platform, reveal } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { setSettings } from "@/lib/store";
import type { BrowserInfo, ExtStatus, ExtTest, HostStatus } from "./model";


const SHOWN_IN =
  platform === "mac"
    ? N_("Paste it into the {name} address bar to open it. The extension folder is shown in Finder")
    : platform === "win"
      ? N_("Paste it into the {name} address bar to open it. The extension folder is shown in File Explorer")
      : N_("Paste it into the {name} address bar to open it. The extension folder is shown in your file manager");


let last: ExtStatus | null = null;


export function useExtStatus(): [ExtStatus | null, () => void, (s: ExtStatus) => void] {
  const [st, setRaw] = useState<ExtStatus | null>(last);
  const setSt = useCallback((s: ExtStatus) => {
    last = s;
    setRaw(s);
  }, []);
  const load = useCallback(() => {
    invoke<ExtStatus>("extension_status")
      .then((s) => s && setSt(s))
      .catch(() => !last && setSt({ connected: false, lastSeen: null, version: null, browser: null }));
  }, [setSt]);
  useEffect(() => {
    load();
    const timer = setInterval(() => !document.hidden && load(), 5000);
    return () => clearInterval(timer);
  }, [load]);
  return [st, load, setSt];
}


export function useExtPath(): string | null {
  const [p, setP] = useState<string | null>(null);
  useEffect(() => {
    invoke<string>("extension_path")
      .then((x) => setP(x || ""))
      .catch(() => setP(""));
  }, []);
  return p;
}


export function runTest(): Promise<ExtTest> {
  return invoke<ExtTest>("extension_test").catch((e) => ({ host: { ok: false }, reply: null, error: errText(e) }));
}


export function register(): Promise<HostStatus | null> {
  return invoke<HostStatus>("extension_register")
    .then((h) => {
      notify(t("Registered again"), t("Browsers will find NexusVL next time"));
      return h;
    })
    .catch((e) => {
      notify(t("Couldn't repair"), errText(e));
      return null;
    });
}


export function openExtPage(b: BrowserInfo, path: string) {
  const fallback = (why?: string) =>
    copyText(b.page)
      .then(() => {
        if (path) reveal(path).catch(() => undefined);
        const how = path ? t(SHOWN_IN, { name: b.name }) : t("Paste it into the {name} address bar to open it", { name: b.name });

        notify(t("Copied {page}", { page: b.page }), why ? t("{reason}. {next}", { reason: why, next: how }) : how);
      })
      .catch(() => notify(t("Type this in the {name} address bar", { name: b.name }), b.page));
  if (!b.help) return fallback();
  invoke("extension_install_help", { browser: b.id })
    .then(() => notify(t("Opened {name}", { name: b.name }), t("If the Extensions page doesn't open, type {page} in the address bar", { page: b.page })))
    .catch((e) => fallback(errText(e)));
}

export function chooseBrowser(id: string) {
  setSettings({ browser: id });
}

export function revealPath(path: string) {
  reveal(path).catch((e) => notify(t("Couldn't open"), errText(e)));
}
