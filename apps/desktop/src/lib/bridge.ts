


import { convertFileSrc, invoke as tauriInvoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { t } from "@/i18n";
import type { ComfyEvent, NexusVLEvent } from "./types";

export const native = isTauri();
export type Platform = "mac" | "win" | "linux";
const detected: Platform = /Mac/.test(navigator.platform) ? "mac" : /Win/.test(navigator.platform) ? "win" : "linux";

const forced = native ? null : new URLSearchParams(location.search).get("os");
export const platform: Platform = forced === "mac" || forced === "win" || forced === "linux" ? forced : detected;

document.documentElement.dataset.os = platform;

type Mock = {
  invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
  listen: (fn: (ev: NexusVLEvent) => void) => () => void;
  listenComfy?: (fn: (ev: ComfyEvent) => void) => () => void;
};
let mock: Mock | null = null;



export async function setupMock(): Promise<boolean> {
  if (!(import.meta.env.DEV || import.meta.env.MODE === "mock")) return false;
  if (native || !new URLSearchParams(location.search).has("mock")) return false;
  const m = await import("../dev/mock");
  mock = m.createMock();
  return true;
}

export function invoke<T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (native) return tauriInvoke<T>(cmd, args);
  if (mock) return mock.invoke(cmd, args) as Promise<T>;
  return Promise.reject(new Error(t("Open this page in NexusVL")));
}


export function listenEvents(fn: (ev: NexusVLEvent) => void): () => void {
  if (native) {
    let off: (() => void) | null = null;
    let dead = false;
    listen<NexusVLEvent>("nexusvl://event", (e) => fn(e.payload)).then((u) => {
      if (dead) u();
      else off = u;
    });
    return () => {
      dead = true;
      off?.();
    };
  }
  if (mock) return mock.listen(fn);
  return () => undefined;
}

/** ComfyUI episode-runner events ride their own `nexusvl://comfy` channel. */
export function listenComfy(fn: (ev: ComfyEvent) => void): () => void {
  if (native) {
    let off: (() => void) | null = null;
    let dead = false;
    listen<ComfyEvent>("nexusvl://comfy", (e) => fn(e.payload)).then((u) => {
      if (dead) u();
      else off = u;
    });
    return () => {
      dead = true;
      off?.();
    };
  }
  if (mock?.listenComfy) return mock.listenComfy(fn);
  return () => undefined;
}


export function fileSrc(p?: string | null): string {
  if (!p) return "";
  if (/^(https?:|data:|blob:)/.test(p)) return p;
  return native ? convertFileSrc(p) : p;
}


export function reportError(msg: string) {
  if (native) tauriInvoke("js_log", { level: "error", msg: msg.slice(0, 2000) }).catch(() => undefined);
  else console.error(msg);
}

if (native) {
  addEventListener("error", (e) => reportError(`${e.message} @ ${(e.filename || "").split("/").pop()}:${e.lineno}`));
  addEventListener("unhandledrejection", (e) => reportError("promise: " + ((e.reason && (e.reason.stack || e.reason)) ?? "")));
}


export function copyText(text: string): Promise<void> {
  if (native) return tauriInvoke("copy_text", { text });
  return navigator.clipboard ? navigator.clipboard.writeText(text) : Promise.reject(new Error(t("The clipboard isn't available")));
}


export function openUrl(url: string): Promise<void> {
  if (native) return tauriInvoke("open_url", { url });
  window.open(url, "_blank", "noopener");
  return Promise.resolve();
}


export function reveal(path?: string | null): Promise<void> {
  if (!path) return Promise.reject(new Error(t("The file hasn't been created yet")));
  return invoke("reveal", { path });
}


export function windowCtl(action: "close" | "min" | "max") {
  invoke("window_ctl", { action }).catch(() => undefined);
}


export function errText(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}
