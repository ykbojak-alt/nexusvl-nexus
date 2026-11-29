

import { t } from "@/i18n";
import type { PopupError } from "./model";

type Msg = { t: string; [k: string]: unknown };
type Reply = { ok: true; v: unknown } | { ok: false; e?: string; code?: string; fail?: PopupError["fail"]; reason?: string };
type Mock = { send: (m: Msg & { tabId: number | null }) => Promise<unknown>; tell: (m: unknown) => void };

let mock: Mock | null = null;

export let tabId: number | null = null;

export const inExtension = typeof chrome !== "undefined" && !!chrome.runtime?.id;

export async function setup(): Promise<void> {
  if (!inExtension) {
    if (import.meta.env.MODE === "mock" || import.meta.env.DEV) {
      const m = await import("./mock");
      mock = m.createMock(new URLSearchParams(location.search));
      tabId = 1;
      return;
    }

    throw new Error("Open this panel from the browser extension");
  }

  const forced = Number(new URLSearchParams(location.search).get("tab"));
  if (forced) {
    tabId = forced;
    return;
  }
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  tabId = tab?.id ?? null;
}


export function send<T>(m: Msg): Promise<T> {
  const msg = { tabId, ...m };
  if (mock) return mock.send(msg) as Promise<T>;
  return chrome.runtime.sendMessage<Reply>(msg).then((r) => {

    if (!r) throw new Error(t("No response"));
    if (!r.ok) throw Object.assign(new Error(r.e || t("That didn't work")), { code: r.code, fail: r.fail, reason: r.reason }) as PopupError;
    return r.v as T;
  });
}


export function tellPage(m: unknown): Promise<unknown> {
  if (mock) {
    mock.tell(m);
    return Promise.resolve();
  }

  if (tabId == null) return Promise.reject(new Error("No active tab"));
  return chrome.tabs.sendMessage(tabId, m);
}


export function closePopup() {
  if (!mock) window.close();
}
