



import { useSyncExternalStore } from "react";
import { toast } from "sonner";
import { joinList, N_, t, type Key } from "@/i18n";
import { copyText, errText, invoke, openUrl, reveal } from "@/lib/bridge";
import { REVEAL, TRASH } from "@/lib/os";
import { notify } from "@/lib/notify";
import { go } from "@/lib/route";
import { addJob, getState, onEvent, useApp } from "@/lib/store";
import type { TaskStatus } from "@/lib/types";
import { copyWithToast } from "@/shell/actions";
import { setHidden } from "./data";
import { fileName, sourceUrl, type Asset, type NewFile, type SubResult } from "./model";


export { REVEAL, TRASH };

export const moveToTrash = () => t("Move to {trash}", { trash: t(TRASH) });



export type OpKind = "convert" | "subtitle" | "trim" | "share" | "concat";
export type Op = {
  st: "queued" | "run" | "ok" | "err";
  /** 0–100 */
  p: number;

  fmt?: string;

  steps?: string[];
  result?: unknown;
  err?: string;

  at: number;

  task?: number;

  label?: string;

  count?: number;

  stopping?: boolean;

  skip?: number[];
};


const CANCELLED = "CANCELLED";

const STOPPED = Symbol("stopped");

let ops: Record<string, Op> = {};
const opSubs = new Set<() => void>();
const opKey = (id: number, k: OpKind) => `${id}:${k}`;
function setOp(id: number, k: OpKind, op: Op | null) {
  const next = { ...ops };
  if (op) next[opKey(id, k)] = op;
  else delete next[opKey(id, k)];
  ops = next;
  opSubs.forEach((f) => f());
}

function bump() {
  ops = { ...ops };
  opSubs.forEach((f) => f());
}
const patchOp = (id: number, k: OpKind, patch: Partial<Op>) => {
  const cur = ops[opKey(id, k)];
  if (cur) setOp(id, k, { ...cur, ...patch });
};
export const getOp = (id: number, k: OpKind): Op | undefined => ops[opKey(id, k)];
export const clearOp = (id: number, k: OpKind) => setOp(id, k, null);

export function useOps(): Record<string, Op> {
  return useSyncExternalStore(
    (f) => {
      opSubs.add(f);
      return () => {
        opSubs.delete(f);
      };
    },
    () => ops,
  );
}
export const opOf = (all: Record<string, Op>, id: number, k: OpKind): Op | undefined => all[opKey(id, k)];


const KIND: Record<string, OpKind> = { convert: "convert", subtitle: "subtitle", trim: "trim", share: "share", concat: "concat" };



export function useOp(id: number, k: OpKind): Op | undefined {
  const all = useOps();
  const tasks = useApp((s) => s.tasks);
  const own = all[opKey(id, k)];
  if (own && (own.st === "run" || own.st === "queued")) return own;
  let ext: TaskStatus | undefined;
  for (const task of Object.values(tasks)) if (task.st === "run" && task.assetId === id && KIND[task.kind] === k && (!ext || task.id > ext.id)) ext = task;
  if (ext)
    return {
      st: "run",
      p: ext.pct,
      at: -ext.id,
      task: ext.id,
      label: ext.title,
      stopping: stopping.has(ext.id),
      fmt: k === "convert" ? ext.title.split("→").pop()?.trim() : undefined,
    };
  return own;
}
onEvent("task", (ev) => {
  const task = ev.task;


  const told = task.st !== "run" ? stopping.get(task.id) : undefined;
  if (told) {
    stopping.delete(task.id);
    bump();
    if (task.st === "cancel") told();
  }
  const k = KIND[task.kind];
  if (!k || task.assetId == null) return;
  const op = getOp(task.assetId, k);
  if (!op || op.st !== "run" || task.st !== "run") return;

  if (op.task == null && !op.skip?.includes(task.id)) patchOp(task.assetId, k, { task: task.id, p: task.pct });
  else if (op.task === task.id) patchOp(task.assetId, k, { p: task.pct });
});


async function run<T>(a: Asset, k: OpKind, cmd: string, args: Record<string, unknown>, extra: Partial<Op> = {}): Promise<T | null | typeof STOPPED> {
  const skip = Object.values(getState().tasks)
    .filter((task) => task.st === "run" && task.assetId === a.id && KIND[task.kind] === k)
    .map((task) => task.id);
  setOp(a.id, k, { st: "run", p: 0, at: Date.now(), skip, ...extra });
  try {
    const r = await invoke<T>(cmd, args);
    patchOp(a.id, k, { st: "ok", p: 100, result: r, stopping: false });
    return r;
  } catch (e) {
    const msg = errText(e);
    if (msg === CANCELLED) {
      setOp(a.id, k, null);
      return STOPPED;
    }
    patchOp(a.id, k, { st: "err", err: msg, stopping: false });
    return null;
  }
}




const stopping = new Map<number, () => void>();


const STOP_NOTE: Record<OpKind, [Key, Key | null]> = {
  convert: [N_("Conversion canceled"), N_("The unfinished file was deleted§legacy-36781094")],
  subtitle: [N_("Subtitle creation canceled"), null],
  trim: [N_("Clip export canceled"), N_("The unfinished file was deleted§legacy-42872681")],
  concat: [N_("Combining canceled"), N_("The unfinished file was deleted§legacy-fdb0a494")],
  share: [N_("Canceled"), null],
};




export function cancelOp(a: Asset, k: OpKind, op: Op) {
  if (op.st === "queued") {
    setOp(a.id, k, null);
    notify(t("Removed from the queue"), a.title);
    return;
  }
  const id = op.task;
  if (op.st !== "run" || id == null || stopping.has(id)) return;
  stopping.set(id, () => {
    const [title, note] = STOP_NOTE[k];
    notify(t(title), note ? `${a.title} · ${t(note)}` : a.title);
  });
  const own = getOp(a.id, k)?.task === id;
  if (own) patchOp(a.id, k, { stopping: true });
  else bump();
  const undo = () => {
    stopping.delete(id);
    if (getOp(a.id, k)?.task === id) patchOp(a.id, k, { stopping: false });
    else bump();
  };
  invoke<boolean>("task_cancel", { id })
    .then((ok) => {

      if (!ok) undo();
    })
    .catch((e) => {
      undo();
      notify(t("Couldn't cancel"), errText(e));
    });
}



export function openFile(a: Asset) {

  if (a.type === "site") {
    invoke("site_open", { id: a.id }).catch((e) => notify(t("Couldn't open the cloned site"), errText(e)));
    return;
  }
  invoke("open_path", { path: a.path }).catch((e) => notify(t("Couldn't open this file"), errText(e)));
}

export function openProject(a: Asset) {
  invoke("site_open_project", { id: a.id }).catch((e) => notify(t("Couldn't open the AI-rebuilt project"), errText(e)));
}

/** Wrap a video/audio/image asset into an editor project and open it (W-070.17:
 * same flow as the Detail "Open in editor" button, reused by the tile context
 * menu). Returns nothing; navigates on success. */
export function openInEditor(a: Asset) {
  invoke<{ projectId: string } | string>("editor_project_from_asset", { assetId: a.id })
    .then((r) => {
      const pid = typeof r === "string" ? r : r?.projectId;
      if (!pid) throw new Error("no project id");
      go("editor", { projectId: pid });
    })
    .catch((e) => notify(t("Couldn't open in editor"), errText(e)));
}
export function revealProject(dir: string) {
  reveal(dir).catch((e) => notify(t("Couldn't open the folder"), errText(e)));
}

export function openSnapshot(path: string) {
  invoke("open_path", { path }).catch((e) => notify(t("This clone has no snapshot"), errText(e)));
}
export function revealFile(a: Asset) {
  reveal(a.path).catch((e) => notify(t("Couldn't open the folder"), errText(e)));
}
export function copyLink(a: Asset) {
  const u = sourceUrl(a);
  if (u) copyWithToast(u, t("Source link copied"));
}
export function openSource(a: Asset) {
  const u = sourceUrl(a);
  if (u) openUrl(u).catch((e) => notify(t("Couldn't open the page§legacy-dbd70e33"), errText(e)));
}
export function copyPath(a: Asset) {
  copyText(a.path)
    .then(() => notify(t("File path copied"), fileName(a.path)))
    .catch((e) => notify(t("Couldn't copy"), errText(e)));
}

export function redownload(a: Asset) {
  const u = sourceUrl(a);
  if (!u) return;
  addJob({ url: u, origin: "ui" })
    .then((j) => {
      notify(t("Added to downloads"), a.title, { label: t("View§legacy-aa7bad4b"), run: () => go("downloads", { t: j.id }) });
    })
    .catch((e) => notify(t("Couldn't start the download"), errText(e)));
}


export const showAsset = (id: number) => go("library", { asset: id });



/** "Add media": pick a file from disk → library_import_file → open it. */
export async function importMediaFile() {
  const r = await invoke<{ assetId: number; path: string } | null>("library_import_file").catch((e) => {
    notify(t("Couldn't add media"), errText(e));
    return null;
  });
  if (!r) return;
  notify(t("Added to Library"));
  go("library", { asset: r.assetId });
}



export async function shareToAI(a: Asset) {
  if (getOp(a.id, "share")?.st === "run") return;
  const r = await run(a, "share", "library_share", { id: a.id });
  if (r === STOPPED) return;
  if (r) notify(t("Copied. You can paste it straight into your AI"), t("The transcript and key frames are on the clipboard"));
  else notify(t("Couldn't send to AI"), getOp(a.id, "share")?.err);
}



export function addTag(a: Asset, tag: string): Promise<string[] | null> {
  const name = tag.trim();
  if (!name || a.tags.includes(name)) return Promise.resolve(null);
  return invoke<string[]>("library_tags", { id: a.id, add: name }).catch((e) => {
    notify(t("Couldn't add the tag"), errText(e));
    return null;
  });
}
export function removeTag(a: Asset, tag: string): Promise<string[] | null> {
  return invoke<string[]>("library_tags", { id: a.id, remove: tag }).catch((e) => {
    notify(t("Couldn't remove the tag"), errText(e));
    return null;
  });
}


export async function tagMany(L: Asset[], tag: string): Promise<boolean> {
  const name = tag.trim();
  if (!name) return false;
  const r = await Promise.all(L.filter((a) => !a.tags.includes(name)).map((a) => invoke("library_tags", { id: a.id, add: name }).then(() => true, () => false)));
  const bad = r.filter((x) => !x).length;
  if (bad) notify(t("Couldn't tag {n} items", { n: bad }), t("“{tag}”", { tag: name }));
  else notify(t("Added tag “{tag}”", { tag: name }), t("{n} items§legacy-7d60072a", { n: L.length }));
  return !bad;
}





const UNDO_MS = 6000;
const waiting = new Map<number, { timer: number; doIt: () => Promise<unknown> }>();

function later(a: Asset, title: string, doIt: () => Promise<unknown>, failTitle: string, onUndo?: () => void) {
  setHidden(a.id, true);
  toast(title, {
    description: a.title,
    duration: UNDO_MS,
    action: {
      label: t("Undo"),
      onClick: () => {
        const w = waiting.get(a.id);
        if (w) clearTimeout(w.timer);
        waiting.delete(a.id);
        setHidden(a.id, false);
        onUndo?.();
      },
    },
  });
  const timer = window.setTimeout(() => {
    waiting.delete(a.id);
    doIt()
      .catch((e) => {
        setHidden(a.id, false);
        notify(failTitle, errText(e));
      })
      .finally(() => {

        window.setTimeout(() => setHidden(a.id, false), 1500);
      });
  }, UNDO_MS);
  waiting.set(a.id, { timer, doIt });
}


export function trash(a: Asset, onUndo?: () => void) {
  const trashName = t(TRASH);
  later(a, t("Moved to {trash}", { trash: trashName }), () => invoke("library_trash", { id: a.id }), t("Couldn't move to {trash}", { trash: trashName }), onUndo);
}

export function removeFromLibrary(a: Asset, onUndo?: () => void) {
  later(a, t("Removed from Library"), () => invoke("library_remove", { id: a.id }), t("Couldn't remove"), onUndo);
}


addEventListener("pagehide", () => {
  for (const w of waiting.values()) {
    clearTimeout(w.timer);
    w.doIt().catch(() => undefined);
  }
  waiting.clear();
});



export async function convert(a: Asset, fmt: string, height: number | null, quality: string | null) {
  const r = await run<NewFile>(a, "convert", "task_convert", { id: a.id, format: fmt, height, quality }, { fmt });
  if (r === STOPPED) return;
  if (r) notify(t("Converted"), t("{title} → {fmt} · Added to Library", { title: a.title, fmt }), { label: t("View§legacy-db8db053"), run: () => showAsset(r.assetId) });
  else notify(t("Conversion didn't finish"), getOp(a.id, "convert")?.err);
}


export async function convertMany(L: Asset[], skipped: string) {
  if (!L.length) {
    notify(t("No videos need converting"), skipped);
    return;
  }
  notify(t("Converting {n} videos", { n: L.length }), skipped || t("They'll be converted one at a time"));
  for (const a of L) setOp(a.id, "convert", { st: "queued", p: 0, at: Date.now(), fmt: "MP4" });
  let ok = 0;
  let stopped = 0;
  const bad: string[] = [];
  for (const a of L) {

    if (getOp(a.id, "convert")?.st !== "queued") {
      stopped++;
      continue;
    }
    const r = await run<NewFile>(a, "convert", "task_convert", { id: a.id, format: "MP4" }, { fmt: "MP4" });
    if (r === STOPPED) stopped++;
    else if (r) ok++;
    else bad.push(a.title);
  }

  if (bad.length)
    notify(
      stopped ? t("{ok} converted, {bad} didn't finish, {stopped} canceled", { ok, bad: bad.length, stopped }) : t("{ok} converted, {bad} didn't finish", { ok, bad: bad.length }),
      joinList(bad.slice(0, 3)),
    );
  else if (!ok) notify(t("All conversions in this batch were canceled"), t("{n} videos", { n: stopped }));
  else notify(stopped ? t("{ok} converted, {stopped} canceled", { ok, stopped }) : t("All converted to MP4"), t("{n} videos · Added to Library", { n: ok }));
}



export type SubOpts = { source: "platform" | "whisper"; language: string | null; format: string; translate_to: string | null };

export async function subtitle(a: Asset, opts: SubOpts, burn: boolean, steps: string[]) {
  const r = await run<SubResult>(a, "subtitle", "task_subtitle", { id: a.id, opts, burn }, { steps });
  if (r === STOPPED) return;
  if (r)
    notify(
      t("Subtitles exported"),
      r.burned ? t("{file} · The video with burned-in subtitles was added to Library too", { file: fileName(r.path) }) : fileName(r.path),
      r.burnedId != null ? { label: t("View§legacy-db8db053"), run: () => showAsset(r.burnedId!) } : { label: t(REVEAL), run: () => reveal(r.path).catch(() => undefined) },
    );
  else notify(t("Couldn't create subtitles"), getOp(a.id, "subtitle")?.err);
}



export type TrimOpts = { start: number; end: number; mute: boolean; precise: boolean; replace_audio: string | null };

export async function trim(a: Asset, opts: TrimOpts, steps: string[], note: string) {
  const r = await run<NewFile>(a, "trim", "task_trim", { id: a.id, opts }, { steps });
  if (r === STOPPED) return;
  if (r) notify(t("Clip exported"), note, { label: t("View§legacy-db8db053"), run: () => showAsset(r.assetId) });
  else notify(t("Couldn't export the clip"), getOp(a.id, "trim")?.err);
}



export async function concat(L: Asset[]) {
  if (L.length < 2) return;
  notify(t("Combine§legacy-95071fbc"), t("{n} videos · Added to Library when done", { n: L.length }));
  const r = await run<NewFile>(L[0], "concat", "task_concat", { ids: L.map((a) => a.id) }, { count: L.length });
  if (r === STOPPED) return;
  if (r) notify(t("Combined"), t("Added to Library"), { label: t("View§legacy-db8db053"), run: () => showAsset(r.assetId) });
  else notify(t("Combining didn't finish"), getOp(L[0].id, "concat")?.err);
}
