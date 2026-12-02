

import { useSyncExternalStore } from "react";

export type Page = "downloads" | "library" | "agent" | "extension" | "generate" | "record" | "editor" | "player";
export const PAGES: Page[] = ["downloads", "library", "agent", "extension", "generate", "record", "editor", "player"];
export type Route = { page: Page; params: URLSearchParams };

function parse(): Route {
  const h = location.hash.replace(/^#\/?/, "");
  const [p, q] = h.split("?");
  const page = (PAGES as string[]).includes(p) ? (p as Page) : "downloads";
  return { page, params: new URLSearchParams(q ?? "") };
}

let current = parse();
const subs = new Set<() => void>();
addEventListener("hashchange", () => {
  current = parse();
  subs.forEach((f) => f());
});

export function useRoute(): Route {
  return useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
    () => current,
  );
}


export function go(page: Page, params?: Record<string, string | number | boolean>) {
  const q = params
    ? Object.entries(params)
        .filter(([, v]) => v !== false)
        .map(([k, v]) => (v === true ? encodeURIComponent(k) : `${encodeURIComponent(k)}=${encodeURIComponent(String(v))}`))
        .join("&")
    : "";
  const next = `#/${page}${q ? "?" + q : ""}`;
  if (location.hash === next) {

    current = parse();
    subs.forEach((f) => f());
  } else location.hash = next;
}


export function clearParams() {
  history.replaceState(null, "", `#/${current.page}`);
  current = { page: current.page, params: new URLSearchParams() };
  subs.forEach((f) => f());
}

declare global {
  interface Window {
    nexusvlGo?: (route: string) => void;
  }
}
window.nexusvlGo = (r: string) => {
  const [p, q] = r.replace(/^\/+/, "").split("?");
  const page = (PAGES as string[]).includes(p) ? (p as Page) : "downloads";
  const params: Record<string, string | boolean> = {};
  new URLSearchParams(q ?? "").forEach((v, k) => (params[k] = v === "" ? true : v));
  go(page, params);
};
