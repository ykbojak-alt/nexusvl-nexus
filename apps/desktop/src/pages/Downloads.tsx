




import {
  CheckmarkCircle02Icon,
  Delete02Icon,
  Download04Icon,
  FileVideoIcon,
  MoreHorizontalIcon,
  PauseIcon,
  PlayIcon,
  PlayListIcon,
  Settings02Icon,
  AlertCircleIcon,
  Cancel01Icon,
} from "@hugeicons/core-free-icons";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { AlertDialog } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { DropdownMenu } from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Tooltip } from "@/components/ui/tooltip";
import { decimal, N_, t, tAny } from "@/i18n";
import { errText, invoke } from "@/lib/bridge";
import { detect, normalizeUrl } from "@/lib/detect";
import { bare, mb } from "@/lib/format";
import { useMinute, useWideEnough } from "@/lib/hooks";
import { notify } from "@/lib/notify";
import { getPref, setPref } from "@/lib/prefs";
import { clearParams, useRoute } from "@/lib/route";
import { addJob, getState, isActive, jobAction, onEvent, setSettings, useApp } from "@/lib/store";
import type { Job } from "@/lib/types";
import { NexusVLLogo, Icon, IconSwap, SiteIcon } from "@/parts";
import { openDialog, queueAhead, useLoginWait } from "@/shell/actions";
import { Topbar } from "@/shell/Topbar";
import { AT, Composer } from "./downloads/Composer";
import { Detail } from "./downloads/Detail";
import { JobRow } from "./downloads/JobRow";
import { SubsRow } from "./downloads/SubsRow";
import { FMT, inTab, recBusy, viewOf, type FmtChoice, type Tab } from "./downloads/model";

const EASE = [0.23, 1, 0.32, 1] as const;



const TRIES = [
  { label: "Big Buck Bunny", site: "youtube", url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ" },
  { label: N_("Sintel trailer"), icon: FileVideoIcon, url: "https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4" },
  { label: N_("M3U8 test stream"), icon: PlayListIcon, url: "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8" },
];

export function Downloads() {
  const jobs = useApp((s) => s.jobs);
  const settings = useApp((s) => s.settings);
  const route = useRoute();
  const reduce = useReducedMotion();
  const wait = useLoginWait();

  const [tab, setTab] = useState<Tab>("run");
  const [sel, setSel] = useState<number | null>(null);
  const [url, setUrl] = useState("");
  const [fmt, setFmtState] = useState<FmtChoice>(() => {
    const f = getPref<string>("fmt", "best");
    return f in FMT ? (f as FmtChoice) : "best";
  });
  const [preset, setPreset] = useState("");
  const [busy, setBusy] = useState(false);
  const [clip, setClip] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState<Job | null>(null);

  const [sheet, setSheet] = useState(false);

  const mainRef = useRef<HTMLElement>(null);
  const colRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const busyRef = useRef(false);

  const all = useMemo(() => Object.values(jobs), [jobs]);
  const lists = useMemo(
    () => ({
      run: all.filter((j) => inTab(j, "run")).sort((a, b) => a.pri - b.pri),
      done: all.filter((j) => inTab(j, "done")).sort((a, b) => (b.doneAt ?? 0) - (a.doneAt ?? 0) || b.id - a.id),
      fail: all.filter((j) => inTab(j, "fail")).sort((a, b) => b.id - a.id),
    }),
    [all],
  );
  const list = lists[tab];

  const tasks = useApp((s) => s.tasks);
  const subs = useMemo(() => {
    const L = Object.values(tasks)
      .filter((x) => x.kind === "subs" && x.st !== "cancel")
      .sort((a, b) => b.id - a.id);
    return { run: L.filter((x) => x.st === "run"), done: L.filter((x) => x.st === "ok"), fail: L.filter((x) => x.st === "err") };
  }, [tasks]);
  const subList = subs[tab];
  const selected = list.find((j) => j.id === sel) ?? list[0] ?? null;
  const mode = all.length || subs.run.length + subs.done.length + subs.fail.length ? "list" : "empty";

  const wide = useWideEnough(mainRef, 900, [mode], () => innerWidth - 16 - (innerWidth <= 760 || getPref("sideOff", false) ? 0 : 244) >= 900);
  const minute = useMinute(tab === "done");


  const live = useRef({ list, selected });
  live.current = { list, selected };


  const keyNav = useRef(false);
  const selectRow = useCallback((id: number) => {
    keyNav.current = false;
    setSel(id);
    setSheet(true);
  }, []);
  const askCancel = useCallback((j: Job) => {

    if (j.got <= 0) {
      jobAction(j.id, "cancel").then((ok) => ok && notify(t("Canceled"), j.title));
      return;
    }
    setCancelling(j);
  }, []);

  const onRowKey = useCallback((e: KeyboardEvent<HTMLLIElement>) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    if (e.target !== e.currentTarget) return;
    e.preventDefault();
    const { list: L, selected: s } = live.current;
    const i = L.findIndex((j) => j.id === s?.id);
    const next = L[Math.max(0, Math.min(L.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))];
    if (!next) return;
    keyNav.current = true;
    setSel(next.id);
    requestAnimationFrame(() => listRef.current?.querySelector<HTMLElement>(`[data-id="${next.id}"]`)?.focus({ preventScroll: false }));
  }, []);

  const setFmt = (f: FmtChoice) => {
    setFmtState(f);
    setPref("fmt", f);
  };


  const pasteClipboard = useCallback(() => {
    invoke<string>("read_clipboard")
      .then((text) => {
        const v = (text ?? "").trim();
        if (normalizeUrl(v)) setUrl(v);
        else if (v) notify(t("The clipboard doesn't have a link"), bare(v).slice(0, 48));
      })
      .catch(() => undefined)
      .finally(() => requestAnimationFrame(() => inputRef.current?.focus()));
  }, []);


  const submit = async (raw: string, fromClip = false) => {
    const d = detect(raw.replace(AT, "").trim());
    if (!d || d.unsupported || busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    try {
      const j = await addJob({ url: d.url, ...FMT[fmt].req, preset: preset || null, origin: fromClip ? "clipboard" : "ui" });
      if (!fromClip) {
        setUrl("");
        setPreset("");
      }
      setTab("run");
      setSel(j.id);
      colRef.current?.scrollTo({ top: 0, behavior: reduce ? "auto" : "smooth" });
      const ahead = queueAhead(j);
      if (ahead) notify(t("Added to the queue"), t("{n} downloads are ahead of it. To get it first, click “Start now”.", { n: ahead }));
    } catch (e) {
      notify(t("Couldn't start the download"), errText(e));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };


  useEffect(() => onEvent("clipboard", (ev) => setClip(ev.url)), []);



  useEffect(() => {
    if (route.page !== "downloads") return;
    const p = route.params;
    let used = false;
    const tb = p.get("tab");
    if (tb === "run" || tb === "done" || tb === "fail") {
      used = true;
      setTab(tb);
    }
    const t = Number(p.get("t"));
    if (p.has("t") && t) {
      used = true;
      const j = getState().jobs[t];
      if (j) {
        setTab((cur) => (inTab(j, cur) ? cur : j.state === "done" ? "done" : "run"));
        setSel(t);
        setSheet(true);
        requestAnimationFrame(() => listRef.current?.querySelector(`[data-id="${t}"]`)?.scrollIntoView({ block: "nearest", behavior: reduce ? "auto" : "smooth" }));
      }
    }
    if (p.has("paste")) {
      used = true;
      pasteClipboard();
    }
    if (used) clearParams();
  }, [route, reduce, pasteClipboard]);


  const firstMode = useRef(mode);
  useEffect(() => {
    if (mode !== firstMode.current) requestAnimationFrame(() => inputRef.current?.focus());
  }, [mode]);


  useEffect(() => {
    if (wide || !sheet) return;
    const f = (e: globalThis.KeyboardEvent) => e.key === "Escape" && setSheet(false);
    addEventListener("keydown", f);
    return () => removeEventListener("keydown", f);
  }, [wide, sheet]);

  const composer = (
    <Composer
      value={url}
      onChange={setUrl}
      fmt={fmt}
      onFmt={setFmt}
      preset={preset}
      onPreset={setPreset}
      busy={busy}
      onSubmit={() => submit(url)}
      onPaste={pasteClipboard}
      inputRef={inputRef}
      autoFocus={mode === "empty"}
    />
  );
  const clipCard = (
    <AnimatePresence>
      {clip && (
        <ClipCard
          key="clip"
          url={clip}
          onDownload={() => {
            const u = clip;
            setClip(null);
            submit(u, true);
          }}
          onFill={() => {
            setUrl(clip);
            setClip(null);
            requestAnimationFrame(() => inputRef.current?.focus());
          }}
          onDismiss={() => setClip(null)}
        />
      )}
    </AnimatePresence>
  );


  const lastCancel = useRef<Job | null>(null);
  if (cancelling) lastCancel.current = cancelling;
  const cj = lastCancel.current;

  const cjRec = !!cj && recBusy(cj);
  const cancelDialog = (
    <AlertDialog
      className="cp"
      open={!!cancelling}
      onOpenChange={(o) => !o && setCancelling(null)}
      title={cjRec ? t("Cancel this recording?") : t("Cancel this download?")}
      description={cj?.title}
      confirmLabel={cjRec ? t("Cancel recording") : t("Cancel download")}
      cancelLabel={cjRec ? t("Keep recording") : t("Keep downloading")}
      danger
      onConfirm={() => {
        if (cj) jobAction(cj.id, "cancel").then((ok) => ok && notify(cjRec ? t("Recording canceled") : t("Download canceled"), cj.title));
      }}
    >
      <p className="cp-dlg-p">
        {cjRec
          ? t("The {size} recorded so far will be deleted. To keep it, click “Stop and save”.", { size: mb(cj.got) })
          : cj && cj.got > 0
            ? t("The {size} already downloaded will be deleted. To finish later, click “Pause”.", { size: mb(cj.got) })
            : t("To finish later, click “Pause”.")}
      </p>
    </AlertDialog>
  );


  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
  }, []);
  const fadeIn = mounted.current ? { opacity: 0 } : false;

  if (mode === "empty")
    return (
      <motion.main key="empty" ref={mainRef} className="cp-main solo" initial={fadeIn} animate={{ opacity: 1 }} transition={{ duration: 0.2, ease: EASE }}>
        <div className="cp-empty" data-tauri-drag-region>
          <div className="cp-empty-in">
            <NexusVLLogo size={44} />
            <h2>{t("Paste a link to start downloading")}</h2>
            <p>{t("Works with thousands of sites like YouTube, Bilibili, X, and Douyin, plus M3U8 and direct links")}</p>
            <div className="cp-empty-clip">{clipCard}</div>
            {composer}
            <div className="cp-tries" aria-label={t("Try these links")}>
              {TRIES.map((x) => (
                <button
                  key={x.url}
                  className="cp-try"
                  title={x.url}
                  onClick={() => {
                    setUrl(x.url);
                    requestAnimationFrame(() => inputRef.current?.focus());
                  }}
                >
                  {x.site ? <SiteIcon site={x.site} size={13} /> : x.icon ? <Icon icon={x.icon} size={14} /> : null}
                  {tAny(x.label)}
                </button>
              ))}
            </div>
            <div className="foot">{t("With the browser extension, you can also click “Download” on videos right on the web page")}</div>
          </div>
        </div>
        {cancelDialog}
      </motion.main>
    );




  const act = lists.run.filter((j) => isActive(j) && !j.choose && !recBusy(j));
  const allPaused = act.length > 0 && act.every((j) => j.state === "pause");
  const running = all.filter((j) => j.state === "run");
  const speed = running.reduce((s, j) => s + (j.phase === "dl" ? j.speed : 0), 0);
  const sub = running.length
    ? t("{n} downloading · {speed} MB/s", { n: running.length, speed: decimal(speed, 1) })
    : act.length
      ? allPaused
        ? t("All paused")
        : t("{n} waiting", { n: act.length })
      : "";
  const conc = settings?.concurrency ?? 3;


  const clearAll = (L: Job[], which: "done" | "fail") => {
    Promise.all(L.map((j) => jobAction(j.id, "remove"))).then((r) => {
      const n = r.filter(Boolean).length;
      if (!n) return;
      if (which === "done") notify(t("Cleared {n} completed downloads", { n }), t("The file and its Library item are still there"));
      else notify(t("Cleared {n} failed downloads", { n }));
    });
  };

  const empty = {
    run: { icon: Download04Icon, title: t("No downloads in progress"), text: t("Paste a link below, or click “Download” on a video in your browser") },
    done: { icon: CheckmarkCircle02Icon, title: t("No completed downloads yet"), text: t("Completed downloads show up here and are added to your Library") },
    fail: { icon: AlertCircleIcon, title: t("No failed downloads"), text: t("If a download runs into a problem, you'll see why here") },
  }[tab];

  return (
    <motion.main key="list" ref={mainRef} className={`cp-main${wide && selected ? "" : " solo"}`} initial={fadeIn} animate={{ opacity: 1 }} transition={{ duration: 0.2, ease: EASE }}>
      <div className="cp-listwrap">
        <div className="cp-col" ref={colRef}>
          <Topbar
            title={t("Downloads§legacy-46f8270c")}
            sub={sub}
            mid={
              <SegmentedControl
                aria-label={t("Download list")}
                size="sm"
                value={tab}
                onChange={(v) => setTab(v as Tab)}
                options={[
                  { value: "run", label: t("In progress"), count: lists.run.length + subs.run.length || undefined },
                  { value: "done", label: t("Completed"), count: lists.done.length + subs.done.length || undefined },
                  { value: "fail", label: t("Failed"), count: lists.fail.length + subs.fail.length || undefined },
                ]}
              />
            }
            end={
              <>
                <Tooltip content={allPaused ? t("Resume all") : t("Pause all")}>
                  <button
                    className="cp-round"
                    aria-label={allPaused ? t("Resume all") : t("Pause all")}
                    disabled={!act.length}
                    onClick={() => invoke(allPaused ? "resume_all" : "pause_all").catch((e) => notify(t("Couldn't do that"), errText(e)))}
                  >
                    <IconSwap k={allPaused ? "play" : "pause"}>
                      <Icon icon={allPaused ? PlayIcon : PauseIcon} size={15} />
                    </IconSwap>
                  </button>
                </Tooltip>
                <DropdownMenu
                  align="end"
                  aria-label={t("More download actions")}
                  items={[
                    {
                      label: t("Download {n} at a time", { n: conc }),
                      icon: Download04Icon,
                      submenu: [1, 2, 3, 4, 5, 6].map((n) => ({ label: t("{n} at a time§legacy-1561cb71", { n }), checked: n === conc, onSelect: () => setSettings({ concurrency: n }) })),
                    },
                    ...(lists.done.length ? [{ label: t("Clear completed"), icon: Delete02Icon, divider: true, onSelect: () => clearAll(lists.done, "done") }] : []),
                    ...(lists.fail.length ? [{ label: t("Clear failed"), icon: Delete02Icon, divider: !lists.done.length, onSelect: () => clearAll(lists.fail, "fail") }] : []),
                    { label: t("Download settings"), icon: Settings02Icon, divider: true, onSelect: () => openDialog("settings") },
                  ]}
                  trigger={({ triggerProps }) => (
                    <button className="cp-round" aria-label={t("More")} {...triggerProps}>
                      <Icon icon={MoreHorizontalIcon} size={16} />
                    </button>
                  )}
                />
              </>
            }
          />
          {list.length || subList.length ? (
            <ul className="cp-jobs" role="listbox" aria-label={t("Download list")} ref={listRef}>
              {                                                    }
              <AnimatePresence key={tab} mode="popLayout" initial={false}>
                {subList.map((x) => (
                  <SubsRow key={`subs-${x.id}`} task={x} layoutOn={list.length + subList.length <= 40} />
                ))}
                {list.map((j) => (
                  <JobRow
                    key={j.id}
                    job={j}
                    view={viewOf(j, !!wait[j.id])}
                    waitKind={wait[j.id]}
                    selected={selected?.id === j.id}
                    ahead={queueAhead(j, jobs)}
                    layoutOn={list.length <= 40}
                    minute={tab === "done" ? minute : 0}
                    onSelect={selectRow}
                    onKeyDown={onRowKey}
                    onAskCancel={askCancel}
                  />
                ))}
              </AnimatePresence>
            </ul>
          ) : (
            <div className="cp-listempty">
              <EmptyState bare tall icon={empty.icon} title={empty.title} text={empty.text} />
            </div>
          )}
        </div>
        <div className="cp-dock">
          {clipCard}
          {composer}
        </div>
      </div>

      {selected && wide && (
        <aside className="cp-detail" aria-label={t("Download details")}>
          <Detail job={selected} view={viewOf(selected, !!wait[selected.id])} onAskCancel={askCancel} instant={keyNav.current} />
        </aside>
      )}
      {!wide && (
        <AnimatePresence>
          {sheet && selected && (

            <motion.aside
              key="sheet"
              className="cp-detail float"
              aria-label={t("Download details")}

              initial={reduce ? { opacity: 0 } : { transform: "translateX(110%)", opacity: 0 }}
              animate={{ ...(reduce ? {} : { transform: "translateX(0%)" }), opacity: 1, transition: { duration: 0.2, ease: [0.165, 0.84, 0.44, 1] } }}
              exit={{ ...(reduce ? {} : { transform: "translateX(110%)" }), opacity: 0, transition: { duration: 0.15, ease: EASE } }}
            >
              <Detail job={selected} view={viewOf(selected, !!wait[selected.id])} onAskCancel={askCancel} instant={keyNav.current} onClose={() => setSheet(false)} />
            </motion.aside>
          )}
        </AnimatePresence>
      )}
      {cancelDialog}
    </motion.main>
  );
}





function ClipCard({ url, onDownload, onFill, onDismiss }: { url: string; onDownload: () => void; onFill: () => void; onDismiss: () => void }) {
  const d = detect(url);

  const reduce = useReducedMotion();
  const shift = (px: number) => (reduce ? {} : { transform: `translateY(${px}px)` });
  const hover = useRef(false);
  const dismiss = useRef(onDismiss);
  dismiss.current = onDismiss;
  useEffect(() => {
    let left = 15_000;
    let last = Date.now();
    const t = setInterval(() => {
      const now = Date.now();
      if (!hover.current && !document.hidden) left -= now - last;
      last = now;
      if (left <= 0) dismiss.current();
    }, 500);
    return () => clearInterval(t);
  }, [url]);
  return (
    <motion.div
      className="cp-suggest"
      role="status"
      initial={{ opacity: 0, ...shift(8) }}
      animate={{ opacity: 1, ...shift(0) }}
      exit={{ opacity: 0, ...shift(8), transition: { duration: 0.15, ease: EASE } }}
      transition={{ duration: 0.2, ease: EASE }}
      onPointerEnter={() => (hover.current = true)}
      onPointerLeave={() => (hover.current = false)}
    >
      <span className="ico">
        <SiteIcon site={d?.site ?? url} size={15} />
      </span>
      <span className="k">{t("You just copied")}</span>
      <motion.button key={url} className="t" title={t("Put it in the box to choose a format first")} onClick={onFill} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: 0.15 }}>
        {bare(url)}
      </motion.button>
      <Button size="sm" className="cp-pill" disabled={!d || d.unsupported} onClick={onDownload}>
        {t("Download")}
      </Button>
      <IconButton icon={Cancel01Icon} label={t("No thanks")} size="sm" onClick={onDismiss} />
    </motion.div>
  );
}
