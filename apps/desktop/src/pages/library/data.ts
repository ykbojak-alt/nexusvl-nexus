

import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { t } from "@/i18n";
import { errText, invoke } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { onEvent } from "@/lib/store";
import { PAGE, queryOf, type Asset, type Filters, type LibPage, type SubInfo } from "./model";



const known = new Map<number, Asset>();
export const remember = (a: Asset) => (known.set(a.id, a), a);
export const knownAsset = (id: number) => known.get(id);


export async function fetchAsset(id: number): Promise<Asset | null> {
  const a = await invoke<Asset | null>("library_get", { id }).catch(() => null);
  return a ? remember(a) : null;
}



let hidden = new Set<number>();
const hiddenSubs = new Set<() => void>();
export function setHidden(id: number, on: boolean) {
  const next = new Set(hidden);
  if (on) next.add(id);
  else next.delete(id);
  hidden = next;
  hiddenSubs.forEach((f) => f());
}
export function useHidden(): Set<number> {
  return useSyncExternalStore(
    (f) => {
      hiddenSubs.add(f);
      return () => {
        hiddenSubs.delete(f);
      };
    },
    () => hidden,
  );
}



export type LibState = {
  items: Asset[];
  total: number;
  all: number;
  sites: [string, number][];
  tags: [string, number][];

  loaded: boolean;

  resetting: boolean;

  done: boolean;
};

const EMPTY: LibState = { items: [], total: 0, all: 0, sites: [], tags: [], loaded: false, resetting: true, done: false };


export function useLibrary(f: Filters) {
  const [st, setSt] = useState<LibState>(EMPTY);
  const live = useRef(st);
  live.current = st;
  const gen = useRef(0);
  const busy = useRef(false);
  const fRef = useRef(f);
  fRef.current = f;


  const load = useCallback(async (reset: boolean, keep = false) => {
    const cur = live.current;
    if (!reset && (busy.current || cur.done)) return;
    const my = reset ? ++gen.current : gen.current;
    busy.current = true;
    if (reset && !keep) setSt((s) => ({ ...s, resetting: true }));
    const offset = reset ? 0 : cur.items.length;
    const limit = reset ? Math.min(1000, Math.max(PAGE, keep ? cur.items.length : 0)) : PAGE;
    try {
      const r = await invoke<LibPage>("library_query", { q: queryOf(fRef.current, offset, limit) });
      if (my !== gen.current) return;
      r.items.forEach(remember);
      setSt((s) => {
        const items = reset ? r.items : s.items.concat(r.items.filter((a) => !s.items.some((b) => b.id === a.id)));
        return { items, total: r.total, all: r.all, sites: r.sites, tags: r.tags, loaded: true, resetting: false, done: items.length >= r.total || !r.items.length };
      });
    } catch (e) {
      if (my === gen.current) {
        setSt((s) => ({ ...s, loaded: true, resetting: false }));
        notify(t("Couldn't load the Library§legacy-fdc6609d"), errText(e));
      }
    } finally {
      if (my === gen.current) busy.current = false;
    }
  }, []);


  const key = JSON.stringify(f);
  useEffect(() => {
    load(true);
  }, [key, load]);


  useEffect(() => {
    let t = 0;
    const off = onEvent("library", () => {
      clearTimeout(t);
      t = window.setTimeout(() => load(true, true), 300);
    });
    return () => {
      off();
      clearTimeout(t);
    };
  }, [load]);

  const loadMore = useCallback(() => load(false), [load]);
  const reload = useCallback(() => load(true, true), [load]);
  return { ...st, loadMore, reload };
}



type Cached<T> = T | "loading" | "err";
function cache<T>() {
  const m = new Map<string, Cached<T>>();
  const subs = new Set<() => void>();
  let ver = 0;
  return {
    get: (k: string) => m.get(k),
    set(k: string, v: Cached<T>) {
      m.set(k, v);
      ver++;
      subs.forEach((f) => f());
    },
    drop(prefix: string) {
      for (const k of [...m.keys()]) if (k.startsWith(prefix)) m.delete(k);
      ver++;
      subs.forEach((f) => f());
    },
    subscribe(f: () => void) {
      subs.add(f);
      return () => {
        subs.delete(f);
      };
    },
    version: () => ver,
  };
}

const waves = cache<number[]>();
const frames = cache<string[]>();
const subInfo = cache<SubInfo>();


let waveQ: Promise<unknown> = Promise.resolve();


export function useWave(a: Asset | null, n: number): number[] | null {
  useSyncExternalStore(waves.subscribe, waves.version);
  const k = a ? `${a.id}:${n}` : "";
  useEffect(() => {
    if (!a || !a.exists || waves.get(k)) return;
    waves.set(k, "loading");
    waveQ = waveQ
      .then(() => invoke<number[]>("library_waveform", { id: a.id, n }))
      .then((v) => waves.set(k, v))
      .catch(() => waves.set(k, "err"));
  }, [a, k, n]);
  const v = k ? waves.get(k) : undefined;
  return Array.isArray(v) ? v : null;
}


export function useFrames(a: Asset | null, n = 10): Cached<string[]> | undefined {
  useSyncExternalStore(frames.subscribe, frames.version);
  const k = a ? `${a.id}:${n}` : "";
  useEffect(() => {
    if (!a || !a.exists || a.type !== "video" || frames.get(k)) return;
    frames.set(k, "loading");
    invoke<string[]>("library_frames", { id: a.id, n })
      .then((v) => frames.set(k, v))
      .catch(() => frames.set(k, "err"));
  }, [a, k, n]);
  return k ? frames.get(k) : undefined;
}


export function useSubInfo(a: Asset | null): Cached<SubInfo> | undefined {
  useSyncExternalStore(subInfo.subscribe, subInfo.version);
  const k = a ? String(a.id) : "";
  useEffect(() => {
    if (!a || subInfo.get(k)) return;
    subInfo.set(k, "loading");
    invoke<SubInfo>("subtitle_tracks", { id: a.id })
      .then((v) => subInfo.set(k, v))
      .catch((e) => subInfo.set(k, { tracks: [], err: errText(e), hasAudio: true, whisper: false, canBurn: false }));
  }, [a, k]);
  return k ? subInfo.get(k) : undefined;
}


export const forgetSubInfo = (id?: number) => subInfo.drop(id == null ? "" : String(id));
