


import type { AppUpdateStatus } from "@/lib/types";
import type { MockHandler } from "./mock";

const q = new URLSearchParams(location.search);
const MODE = q.get("upd") ?? "idle";
const NEXT = "0.3.0";
const MIN = 60_000;

function initial(auto: boolean): AppUpdateStatus {
  const base: AppUpdateStatus = {
    current: MODE === "updated" ? NEXT : "0.2.0",
    state: "idle",
    latest: null,
    progress: null,
    lastCheck: Date.now() - 47 * MIN,
    error: null,
    blocked: null,
    kind: MODE === "deb" ? "deb" : "app",
    updatedFrom: MODE === "updated" ? "0.2.0" : null,
    installOnQuit: MODE !== "deb",
    auto,
  };
  switch (MODE) {
    case "available":
      return { ...base, state: "available", latest: NEXT, auto: false };
    case "downloading":
      return { ...base, state: "downloading", latest: NEXT, progress: 0.45 };
    case "ready":
    case "deb":
      return { ...base, state: "ready", latest: NEXT };
    case "failed":
      return { ...base, state: "ready", latest: NEXT, error: { step: "install", message: "You don't have permission to write to the Applications folder", at: Date.now() - 5 * MIN } };
    case "dmg":
      return { ...base, state: "available", latest: NEXT, blocked: "dmg" };
    default:
      return base;
  }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

export const updateHandlers: Record<string, MockHandler> = (() => {
  let st: AppUpdateStatus | null = null;
  const cur = (auto: boolean) => (st ??= initial(auto));
  const set = (patch: Partial<AppUpdateStatus>, emit: (ev: { type: "app_update"; status: AppUpdateStatus }) => void) => {
    st = { ...st!, ...patch };
    emit({ type: "app_update", status: st });
    return st;
  };

  const download = async (emit: (ev: { type: "app_update"; status: AppUpdateStatus }) => void, still: boolean) => {
    set({ state: "downloading", latest: NEXT, progress: 0 }, emit);
    for (let i = 1; i <= 8 && !still; i++) {
      await sleep(250);
      set({ progress: i / 8 }, emit);
    }
    return set({ state: "ready", progress: null, error: null }, emit);
  };
  return {
    app_update_status: (_a, ctx) => ({ ...cur(ctx.state.settings.appAutoUpdate ?? true), auto: ctx.state.settings.appAutoUpdate ?? true }),
    app_update_check: async (_a, ctx) => {
      const s = cur(ctx.state.settings.appAutoUpdate ?? true);
      const emit = ctx.emit as never;
      set({ state: "checking" }, emit);
      await sleep(ctx.still ? 0 : 900);
      if (s.blocked) return set({ state: "available", latest: NEXT, lastCheck: Date.now() }, emit);
      if (MODE === "idle" || MODE === "updated") return set({ state: "idle", latest: null, lastCheck: Date.now() }, emit);
      if (!(ctx.state.settings.appAutoUpdate ?? true)) return set({ state: "available", latest: NEXT, lastCheck: Date.now() }, emit);
      return download(emit, ctx.still);
    },
    app_update_download: async (_a, ctx) => {
      cur(ctx.state.settings.appAutoUpdate ?? true);
      return download(ctx.emit as never, ctx.still);
    },
    app_update_restart: async () => {
      await sleep(800);
      throw new Error("The demo build can't be relaunched");
    },
  };
})();
