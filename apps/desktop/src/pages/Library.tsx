






import { Album02Icon, ArrowDown01Icon, CheckmarkSquare02Icon, Search01Icon, Cancel01Icon, Download04Icon, SparklesIcon, FolderLibraryIcon, Tag01Icon, Settings02Icon, GitMergeIcon } from "@hugeicons/core-free-icons";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { Button } from "@/components/ui/button";
import { ContextMenu } from "@/components/ui/context-menu";
import { AlertDialog } from "@/components/ui/dialog";
import { DropdownMenu, type DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { ShimmerText } from "@/components/ui/shimmer-loader";
import { TextField } from "@/components/ui/text-field";
import { Tooltip } from "@/components/ui/tooltip";
import { t, tAny } from "@/i18n";
import { home } from "@/lib/format";
import { useDelayed, useWideEnough } from "@/lib/hooks";
import { notify } from "@/lib/notify";
import { isMac, modKey } from "@/lib/os";
import { getPref, setPref } from "@/lib/prefs";
import { clearParams, go, useRoute } from "@/lib/route";
import { onEvent, setState, useApp } from "@/lib/store";
import { Icon, SiteIcon, TipIcon } from "@/parts";
import { Topbar } from "@/shell/Topbar";
import { moveToTrash, openFile, removeFromLibrary, TRASH, trash, useOps } from "./library/act";
import { BatchBar } from "./library/Batch";
import { fetchAsset, knownAsset, useHidden, useLibrary } from "./library/data";
import { Detail } from "./library/Detail";
import { GridSkeleton, Tile } from "./library/Grid";
import { assetMenu, type Tool } from "./library/menu";
import { clearAiTags, fileRest } from "./library/categories";
import { OrganizeDialog, type OrganizeMode } from "./library/Organize";
import { openSettingsAt } from "@/shell/actions";
import { anyFilter, DAYS, dayLabel, emptyText, extraFilters, filterLabel, gridColumns, isMedia, isRecording, NO_FILTERS, siteKeyOf, type Asset, type Filters, type KindFilter } from "./library/model";
import { invoke } from "@/lib/bridge";
import type { RecorderStatus, ScreenRecording } from "@/lib/types";
import "./library/library.css";

const EASE = [0.23, 1, 0.32, 1] as const;


let lastFilters: Filters = NO_FILTERS;

export function Library() {
  const route = useRoute();
  const tasks = useApp((s) => s.tasks);
  const ops = useOps();
  const hidden = useHidden();
  const reduce = useReducedMotion();

  const [filters, setFilters] = useState<Filters>(lastFilters);
  const [qText, setQText] = useState(lastFilters.q);
  const lib = useLibrary(filters);

  // M4: screen recordings. The backend keeps them in the screen_recordings table;
  // recorder_list returns the newest 50. When the Recordings filter is active we
  // show them as their own grid (they may not be imported into assets yet).
  const [recordings, setRecordings] = useState<ScreenRecording[] | null>(null);
  const recordingMode = filters.kind === "recording";
  useEffect(() => {
    if (!recordingMode) return;
    let live = true;
    invoke<ScreenRecording[]>("recorder_list")
      .then((L) => live && setRecordings(L ?? []))
      .catch(() => live && setRecordings([]));
    return () => {
      live = false;
    };
  }, [recordingMode, lib.loaded]);

  const [selId, setSelId] = useState<number | null>(() => getPref<number | null>("libSel", null));

  const [extra, setExtra] = useState<Asset | null>(null);

  const [instant, setInstant] = useState(false);
  const [sheet, setSheet] = useState(false);
  const [tool, setToolState] = useState<Tool>(() => getPref<Tool>("libTool", "convert"));

  const [toolBump, setToolBump] = useState(0);
  const [picked, setPicked] = useState<number[]>([]);

  const [kbdPick, setKbdPick] = useState(false);
  const [selectMode, setSelectMode] = useState(false);
  const [trashing, setTrashing] = useState<Asset | null>(null);

  const [org, setOrg] = useState<OrganizeMode | null>(null);
  const lastOrg = useRef<OrganizeMode>("organize");
  if (org) lastOrg.current = org;
  const cats = useApp((s) => s.categories);
  const uncategorized = useApp((s) => s.uncategorized);
  const [hintOff, setHintOff] = useState(() => getPref<boolean>("orgHintOff", false));

  const mainRef = useRef<HTMLElement>(null);
  const colRef = useRef<HTMLDivElement>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  const anchor = useRef<number | null>(null);

  const scrollTo = useRef<number | null>(null);
  const [scrollTick, setScrollTick] = useState(0);


  useEffect(() => {
    const timer = setTimeout(() => setFilters((f) => (f.q === qText ? f : { ...f, q: qText })), 200);
    return () => clearTimeout(timer);
  }, [qText]);
  useEffect(() => {
    lastFilters = filters;

    setState({ libCat: filters.cat });
  }, [filters]);
  useEffect(() => () => setState({ libCat: "" }), []);

  useEffect(() => {
    if (filters.cat && filters.cat !== "none" && cats.length >= 0 && !cats.some((c) => String(c.id) === filters.cat)) {
      const t0 = setTimeout(() => setFilters((f) => (f.cat && f.cat !== "none" && !cats.some((c) => String(c.id) === f.cat) ? { ...f, cat: "" } : f)), 300);
      return () => clearTimeout(t0);
    }
  }, [cats, filters.cat]);

  const items = useMemo(() => lib.items.filter((a) => !hidden.has(a.id)), [lib.items, hidden]);

  // M4: when in recording mode, merge recordings into the items list
  const recordingItems = useMemo(() => {
    if (!recordingMode || !recordings) return [];
    return recordings.map((r) => ({
      id: -r.id, // negative ids to avoid collision with library assets
      type: "recording" as const,
      title: r.title,
      desc: "",
      url: "",
      page: "",
      src: "Capptivo",
      uploader: "",
      path: r.path,
      fmt: "MP4",
      width: 1920,
      height: 1080,
      durS: r.durationMs / 1000,
      bytes: r.bytes,
      thumb: null,
      tags: [],
      created_at: r.startedAt,
      parent_id: null,
      has_transcript: r.hasSubtitles,
      res: "1920×1080",
      dur: r.durationMs > 0 ? `${Math.floor(r.durationMs / 60000)}:${String(Math.floor((r.durationMs % 60000) / 1000)).padStart(2, "0")}` : "—",
      size: r.bytes > 1e6 ? `${(r.bytes / 1e6).toFixed(1)} MB` : `${Math.round(r.bytes / 1e3)} KB`,
      when: dayLabel(r.startedAt),
      day: Math.floor((Date.now() - r.startedAt) / 864e5),
      exists: true,
      category_id: null,
      category_by: "",
      ai_tags: [],
    }));
  }, [recordingMode, recordings]);

  const displayItems = useMemo(() => {
    if (recordingMode) return recordingItems;
    return items;
  }, [recordingMode, items, recordingItems]);

  const hasMore = lib.loaded && !lib.done && items.length > 0;
  const moreSlow = useDelayed(hasMore, 300);

  const hiddenInList = lib.items.length - items.length;
  const total = recordingMode ? recordingItems.length : Math.max(0, lib.total - hiddenInList);
  const all = recordingMode ? recordingItems.length : Math.max(0, lib.all - hiddenInList);


  const [fetching, setFetching] = useState<number | null>(null);
  const prevSel = useRef<Asset | null>(null);
  const inList = items.find((a) => a.id === selId);
  const selected: Asset | null =
    inList ?? (extra && extra.id === selId && !hidden.has(extra.id) ? extra : null) ?? (fetching != null && fetching === selId ? prevSel.current : lib.loaded ? (items[0] ?? null) : null);
  prevSel.current = selected;
  const selecting = selectMode || picked.length > 0;
  const pickedAssets = useMemo(() => picked.map((id) => items.find((a) => a.id === id) ?? knownAsset(id)).filter(Boolean) as Asset[], [picked, items]);


  const wide = useWideEnough(mainRef, 900, [], () => innerWidth - 16 - (innerWidth <= 760 || getPref("sideOff", false) ? 0 : 244) >= 900);


  const live = useRef({ items, selected, selecting, picked, wide });
  live.current = { items, selected, selecting, picked, wide };




  const select = useCallback((id: number, how: "mouse" | "key" | "nav" = "mouse") => {
    setSelId(id);
    setPref("libSel", id);
    setInstant(how !== "mouse");
    if (how !== "nav") setSheet(true);
  }, []);


  const fetchOne = useCallback((id: number, loud: boolean) => {
    setFetching(id);
    fetchAsset(id).then((a) => {
      setFetching((f) => (f === id ? null : f));
      if (a) setExtra(a);
      else if (loud) notify(t("Couldn't find this item"), t("It may have been removed from the Library"));
    });
  }, []);


  const selectById = useCallback(
    (id: number) => {
      select(id);
      scrollTo.current = id;
      setScrollTick((n) => n + 1);
      if (!live.current.items.some((a) => a.id === id)) fetchOne(id, true);
    },
    [select, fetchOne],
  );



  const restored = useRef(false);
  useEffect(() => {
    if (!lib.loaded || restored.current) return;
    restored.current = true;
    if (selId != null && !inList && !(extra && extra.id === selId) && fetching !== selId) fetchOne(selId, false);
  }, [lib.loaded, selId, inList, extra, fetching, fetchOne]);


  useEffect(
    () =>
      onEvent("library", () => {
        const x = live.current.selected;
        if (x && !live.current.items.some((a) => a.id === x.id)) fetchAsset(x.id).then((a) => a && setExtra(a));
      }),
    [],
  );



  useEffect(() => {
    const id = scrollTo.current;
    if (id == null || !lib.loaded) return;
    scrollTo.current = null;
    if (items.some((a) => a.id === id)) requestAnimationFrame(() => gridRef.current?.querySelector<HTMLElement>(`[data-id="${id}"]`)?.scrollIntoView({ block: "nearest" }));
  }, [items, lib.loaded, scrollTick]);



  useEffect(() => {
    if (route.page !== "library") return;
    const p = route.params;
    let used = false;
    const id = Number(p.get("asset"));
    if (p.has("asset") && id) {
      used = true;
      selectById(id);
    }

    if (p.has("org")) {
      used = true;
      setOrg(p.get("org") === "manage" ? "manage" : "organize");
    }

    if (p.has("cat")) {
      used = true;
      const c = p.get("cat") ?? "";
      setFilters((f) => (f.cat === c ? f : { ...f, cat: c }));
    }
    if (p.has("search")) {
      used = true;
      requestAnimationFrame(() => {
        searchRef.current?.focus();
        searchRef.current?.select();
      });
    }
    if (used) clearParams();
  }, [route, selectById]);



  const fill = useCallback(() => {
    const el = colRef.current;
    if (el && el.scrollHeight - el.scrollTop - el.clientHeight < 600) lib.loadMore();
  }, [lib.loadMore]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (lib.loaded && !lib.done) requestAnimationFrame(fill);
  }, [lib.loaded, lib.done, items.length, fill]);


  const fkey = JSON.stringify(filters);
  const firstKey = useRef(fkey);
  useEffect(() => {
    if (fkey === firstKey.current) return;
    firstKey.current = fkey;
    colRef.current?.scrollTo({ top: 0 });

    setExtra(null);
  }, [fkey]);



  const togglePick = useCallback((id: number, kbd = false) => {
    setKbdPick(kbd);
    setPicked((L) => (L.includes(id) ? L.filter((x) => x !== id) : [...L, id]));
  }, []);
  const clearPicks = useCallback(() => {
    setPicked([]);
    setSelectMode(false);
  }, []);

  const onPress = useCallback(
    (a: Asset, e: MouseEvent) => {
      const L = live.current;
      if (e.shiftKey && anchor.current != null) {

        const i = L.items.findIndex((x) => x.id === anchor.current);
        const j = L.items.findIndex((x) => x.id === a.id);
        if (i >= 0 && j >= 0) {
          const range = L.items.slice(Math.min(i, j), Math.max(i, j) + 1).map((x) => x.id);
          setKbdPick(false);
          setPicked((P) => [...P, ...range.filter((id) => !P.includes(id))]);
          return;
        }
      }
      anchor.current = a.id;
      if (modKey(e) || L.selecting) togglePick(a.id);
      else select(a.id);
    },
    [select, togglePick],
  );


  const onOpen = useCallback((a: Asset) => {
    if (!live.current.selecting) openFile(a);
  }, []);



  const onTileKey = useCallback(
    (a: Asset, e: KeyboardEvent<HTMLDivElement>) => {
      if (e.target !== e.currentTarget) return;
      const L = live.current;
      const i = L.items.findIndex((x) => x.id === a.id);
      const cols = gridColumns(gridRef.current);
      const step: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols };
      let next: number | null = null;
      if (e.key in step) next = Math.max(0, Math.min(L.items.length - 1, i + step[e.key]));
      else if (e.key === "Home") next = 0;
      else if (e.key === "End") next = L.items.length - 1;
      if (next != null) {
        e.preventDefault();
        const b = L.items[next];
        if (!b) return;

        if (e.shiftKey) {
          setKbdPick(true);
          setPicked((P) => (P.includes(b.id) ? P : [...P, b.id]));
        }
        select(b.id, "nav");
        requestAnimationFrame(() => gridRef.current?.querySelector<HTMLElement>(`[data-id="${b.id}"]`)?.focus());
        return;
      }
      if (e.key === " ") {
        e.preventDefault();
        togglePick(a.id, true);
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (L.selecting) togglePick(a.id, true);
        else select(a.id, "key");
      } else if (((e.key === "Backspace" || e.key === "Delete") && modKey(e)) || (!isMac && e.key === "Delete" && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey)) {

        e.preventDefault();
        if (a.exists) setTrashing(a);
        else askRemove(a);
      }
    },
    [select, togglePick], // eslint-disable-line react-hooks/exhaustive-deps
  );


  useEffect(() => {
    const f = (e: globalThis.KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      const typing = !!el?.closest("input, textarea, select, [contenteditable]");
      const inLayer = !!el?.closest("dialog, [popover], [role=menu]");
      if (modKey(e) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        searchRef.current?.focus();
        searchRef.current?.select();
      } else if (modKey(e) && e.key.toLowerCase() === "a" && !typing && !inLayer) {
        e.preventDefault();
        setKbdPick(true);
        setPicked(live.current.items.map((a) => a.id));
      } else if (e.key === "Escape" && !typing && !inLayer && !e.defaultPrevented) {
        if (live.current.picked.length || selectMode) clearPicks();
        else if (!live.current.wide) setSheet(false);
      }
    };
    addEventListener("keydown", f);
    return () => removeEventListener("keydown", f);
  }, [selectMode, clearPicks]);




  const stepAway = useCallback(
    (a: Asset) => {
      const L = live.current.items;
      const k = L.findIndex((x) => x.id === a.id);
      setPicked((P) => P.filter((id) => id !== a.id));
      if (live.current.selected?.id !== a.id) return;
      const next = L[k + 1] ?? L[k - 1];
      if (next) select(next.id, "nav");
      else setSheet(false);
    },
    [select],
  );
  const askRemove = useCallback(
    (a: Asset) => {
      stepAway(a);
      removeFromLibrary(a, () => select(a.id));
    },
    [stepAway, select],
  );
  const askTrash = useCallback((a: Asset) => setTrashing(a), []);
  const lastTrash = useRef<Asset | null>(null);
  if (trashing) lastTrash.current = trashing;
  const tj = lastTrash.current;



  const setTool = useCallback((tl: Tool) => {
    setToolState(tl);
    setPref("libTool", tl);
    setPref("lsec:tools", true);
  }, []);
  const openTool = useCallback(
    (a: Asset, tl: Tool) => {
      select(a.id);
      setTool(tl);
      setToolBump((n) => n + 1);
    },
    [select, setTool],
  );



  const progressOf = useMemo(() => {
    const m = new Map<number, number>();
    for (const task of Object.values(tasks)) if (task.st === "run" && task.assetId != null) m.set(task.assetId, Math.max(m.get(task.assetId) ?? 0, task.pct));
    for (const [k, op] of Object.entries(ops)) {
      const id = Number(k.split(":")[0]);
      if (op.st === "queued" && !m.has(id)) m.set(id, -1);
      if (op.st === "run" && !m.has(id)) m.set(id, op.p);
    }
    return m;
  }, [tasks, ops]);



  const catTitle = filters.cat === "none" ? t("Uncategorized") : filters.cat ? (cats.find((c) => String(c.id) === filters.cat)?.name ?? "") : "";
  const setF = (patch: Partial<Filters>) => setFilters((f) => ({ ...f, ...patch }));
  const clearFilters = () => {
    setQText("");

    setFilters((f) => ({ ...NO_FILTERS, cat: f.cat }));
  };
  const sub = !lib.loaded ? "" : anyFilter(filters) ? t("{total} / {n} items", { total, n: all }) : t("{n} items§legacy-d2425bfe", { n: all });


  const filterItems: DropdownMenuItem[] = useMemo(() => {
    const top = lib.sites.slice(0, 7);
    const rest = lib.sites.slice(7);
    const siteItem = ([s, n]: [string, number]): DropdownMenuItem => ({
      label: tAny(s),
      description: t("{n} items§legacy-d2425bfe", { n }),
      logo: <SiteIcon site={siteKeyOf(s)} size={14} />,
      checked: filters.site === s,
      onSelect: () => setF({ site: filters.site === s ? "" : s }),
    });
    const L: DropdownMenuItem[] = [{ label: t("All sources"), checked: !filters.site, onSelect: () => setF({ site: "" }) }, ...top.map(siteItem)];
    if (rest.length) L.push({ label: t("More sources"), description: rest.some(([s]) => s === filters.site) ? tAny(filters.site) : undefined, submenu: rest.map(siteItem) });
    DAYS.forEach((d, i) => L.push({ label: t(d.label), divider: i === 0, checked: filters.days === d.v, onSelect: () => setF({ days: d.v }) }));
    if (lib.tags.length)
      L.push({
        label: t("Tags"),
        description: filters.tag || t("All"),
        divider: true,
        submenu: [
          { label: t("All tags"), checked: !filters.tag, onSelect: () => setF({ tag: "" }) },
          ...lib.tags.slice(0, 40).map(([tag, n]) => ({ label: tag, description: t("{n} items§legacy-d2425bfe", { n }), checked: filters.tag === tag, onSelect: () => setF({ tag }) })),
        ],
      });
    if (cats.length)
      L.push({
        label: t("Category"),
        description: catTitle || t("All"),
        divider: !lib.tags.length,
        submenu: [
          { label: t("All categories"), checked: !filters.cat, onSelect: () => setF({ cat: "" }) },
          ...cats.map((c) => ({ label: c.name, description: t("{n} items§legacy-d2425bfe", { n: c.count }), checked: filters.cat === String(c.id), onSelect: () => setF({ cat: String(c.id) }) })),
          { label: t("Uncategorized"), description: t("{n} items§legacy-d2425bfe", { n: uncategorized }), divider: true, checked: filters.cat === "none", onSelect: () => setF({ cat: "none" }) },
        ],
      });
    if (extraFilters(filters)) L.push({ label: t("Clear filters"), icon: Cancel01Icon, divider: true, onSelect: () => setF({ site: "", days: 0, tag: "" }) });
    return L;
  }, [lib.sites, lib.tags, filters, cats, uncategorized, catTitle]); // eslint-disable-line react-hooks/exhaustive-deps


  const orgItems: DropdownMenuItem[] = [
    { label: t("File uncategorized items"), icon: FolderLibraryIcon, description: uncategorized ? t("{n} items§legacy-d2425bfe", { n: uncategorized }) : undefined, disabled: !uncategorized, onSelect: () => void fileRest() },
    { label: t("Reorganize…"), icon: SparklesIcon, onSelect: () => setOrg("organize") },
    { label: t("Manage categories…"), icon: GitMergeIcon, onSelect: () => setOrg("manage") },
    { label: t("Remove tags added by AI"), icon: Tag01Icon, divider: true, onSelect: () => void clearAiTags() },
    { label: t("AI model settings…"), icon: Settings02Icon, onSelect: () => openSettingsAt("ai") },
  ];

  const topbar = (
    <Topbar
      title={catTitle || t("Library")}
      sub={sub}
      mid={
        <SegmentedControl
          aria-label={t("Item type")}
          size="sm"
          value={filters.kind || "all"}
          onChange={(v) => setF({ kind: (v === "all" ? "" : v) as KindFilter })}
          options={[
            { value: "all", label: t("All") },
            { value: "video", label: t("Videos§legacy-b3f74a89") },
            { value: "audio", label: t("Audio§legacy-bbafae6b") },
            { value: "image", label: t("Images") },
            { value: "web", label: t("Web pages") },
            { value: "recording", label: t("Recordings") },
          ]}
        />
      }
      end={
        <>
          <TextField
            ref={searchRef}
            size="sm"
            type="search"
            aria-label={t("Search Library")}
            placeholder={t("Search titles, tags and subtitles")}
            prefix={<Icon icon={Search01Icon} size={15} />}
            className="cp-libsearch lib-search"
            value={qText}
            clearable
            onChange={(e) => setQText(e.target.value)}
            onKeyDown={(e) => {

              if (e.key === "ArrowDown" && items.length) {
                e.preventDefault();
                const id = live.current.selected?.id ?? items[0].id;
                gridRef.current?.querySelector<HTMLElement>(`[data-id="${id}"]`)?.focus();
              }
            }}
          />
          <DropdownMenu
            align="end"
            aria-label={t("Filter items")}
            items={filterItems}
            trigger={({ triggerProps }) => (
              <Button variant="ghost" size="sm" className="lib-filter" data-on={extraFilters(filters) || undefined} iconRight={<Icon icon={ArrowDown01Icon} size={14} />} {...triggerProps}>
                {filterLabel(filters)}
              </Button>
            )}
          />
          {cats.length ? (
            <DropdownMenu
              align="end"
              aria-label={t("Organize with AI")}
              items={orgItems}
              trigger={({ triggerProps }) => (
                <Tooltip content={t("Organize with AI")}>
                  <button className="cp-round lib-org" aria-label={t("Organize with AI")} {...triggerProps}>
                    <Icon icon={SparklesIcon} size={16} />
                  </button>
                </Tooltip>
              )}
            />
          ) : (
            <Tooltip content={t("Organize with AI: sort items by content")}>
              <button className="cp-round lib-org" aria-label={t("Organize with AI")} onClick={() => setOrg("organize")}>
                <Icon icon={SparklesIcon} size={16} />
              </button>
            </Tooltip>
          )}
          <Tooltip content={selecting ? t("Stop selecting") : t("Select multiple to convert, combine or tag them together")}>
            <button
              className="cp-round lib-multi"
              aria-label={selecting ? t("Stop selecting") : t("Select multiple")}
              aria-pressed={selecting}
              onClick={() => (selecting ? clearPicks() : setSelectMode(true))}
            >
              <Icon icon={CheckmarkSquare02Icon} size={16} />
            </button>
          </Tooltip>
        </>
      }
    />
  );



  const numbered = picked.length > 1;
  const focusId = selected && items.some((a) => a.id === selected.id) ? selected.id : (items[0]?.id ?? null);
  const empty = emptyText(lib.all, filters);

  const grid = !lib.loaded ? (
    <GridSkeleton />
  ) : items.length ? (
    <ContextMenu
      aria-label={t("Item actions")}
      onOpenChange={(open, el) => {

        const id = Number(el?.closest<HTMLElement>("[data-id]")?.dataset.id);
        if (open && id && !live.current.selecting) select(id);
      }}
      items={(el) => {
        const id = Number(el.closest<HTMLElement>("[data-id]")?.dataset.id);
        const a = live.current.items.find((x) => x.id === id);
        if (!a) return [];
        return assetMenu(a, { tool: openTool, pick: (x) => togglePick(x.id), picked: live.current.picked.includes(a.id), askTrash, askRemove });
      }}
    >
      <div ref={gridRef} className="cp-grid lib-grid" role="listbox" aria-label={t("Items")} aria-multiselectable={selecting} data-selecting={selecting || undefined} data-kbd={kbdPick || undefined}>
        {items.map((a) => (
          <Tile
            key={a.id}
            a={a}
            selected={selecting ? picked.includes(a.id) : selected?.id === a.id}
            pick={picked.indexOf(a.id) + 1}
            numbered={numbered}
            progress={progressOf.get(a.id) ?? null}
            focusable={a.id === focusId}
            onPress={onPress}
            onPick={(x) => togglePick(x.id)}
            onOpen={onOpen}
            onKey={onTileKey}
          />
        ))}
      </div>
    </ContextMenu>
  ) : (
    <div className="cp-listempty">
      <EmptyState
        bare
        tall
        icon={lib.all || anyFilter(filters) ? Search01Icon : Album02Icon}
        title={empty.title}
        text={empty.text}
        action={
          empty.clear ? (
            <Button variant="secondary" size="sm" className="cp-pill" onClick={clearFilters}>
              {t("Clear filters and search")}
            </Button>
          ) : !lib.all ? (
            <Button variant="secondary" size="sm" className="cp-pill" icon={<Icon icon={Download04Icon} size={14} />} onClick={() => go("downloads")}>
              {t("Go to Downloads")}
            </Button>
          ) : undefined
        }
      />
    </div>
  );

  const detail = (onClose?: () => void) =>
    selected && (
      <Detail
        a={selected}
        instant={instant}
        tool={isMedia(selected) ? tool : "convert"}
        onTool={setTool}
        onAskTrash={askTrash}
        onAskRemove={askRemove}
        onOpenAsset={selectById}
        openTools={toolBump}
        onClose={onClose}
      />
    );

  return (
    <main ref={mainRef} className={`cp-main cp-lib${wide && selected ? "" : " solo"}`}>
      <div className="cp-listwrap">
        <div className="cp-col lib-col" ref={colRef} onScroll={fill} data-batch={selecting || undefined}>
          {topbar}
          {lib.loaded && !cats.length && !hintOff && lib.all >= 8 && !filters.cat && (
            <div className="cp-note lib-orghint">
              <Icon icon={SparklesIcon} size={16} />
              <div className="grow">
                {t("Hard to find things? Let AI sort your library by content")}
                <small>{t("Uses your own model service. You can change the categories afterwards, and new downloads are filed automatically")}</small>
              </div>
              <Button variant="secondary" size="sm" className="cp-pill" onClick={() => setOrg("organize")}>
                {t("Organize with AI")}
              </Button>
              <TipIcon
                size="sm"
                variant="ghost"
                icon={Cancel01Icon}
                label={t("Don't show again")}
                onClick={() => {
                  setHintOff(true);
                  setPref("orgHintOff", true);
                }}
              />
            </div>
          )}
          {grid}
          {hasMore && (
            <div className="lib-more" aria-live="polite">
              {moreSlow && <ShimmerText className="cp-wait">{t("Loading more")}</ShimmerText>}
            </div>
          )}
        </div>
        <div className="lib-batch-wrap">
          <AnimatePresence>{selecting && <BatchBar key="batch" picked={pickedAssets} tags={lib.tags} onClear={clearPicks} onDone={clearPicks} />}</AnimatePresence>
        </div>
      </div>

      {selected && wide && (
        <aside className="cp-detail" aria-label={t("Item details")}>
          {detail()}
        </aside>
      )}
      {!wide && (
        <AnimatePresence>
          {sheet && selected && (



            <motion.aside
              key="sheet"
              className="cp-detail float"
              aria-label={t("Item details")}
              initial={reduce ? { opacity: 0 } : { transform: "translateX(110%)", opacity: 0 }}
              animate={{ transform: "translateX(0%)", opacity: 1, transition: { duration: 0.2, ease: [0.165, 0.84, 0.44, 1] } }}
              exit={reduce ? { opacity: 0, transition: { duration: 0.15, ease: EASE } } : { transform: "translateX(110%)", opacity: 0, transition: { duration: 0.15, ease: EASE } }}
            >
              {detail(() => setSheet(false))}
            </motion.aside>
          )}
        </AnimatePresence>
      )}

      <OrganizeDialog open={!!org} mode={org ?? lastOrg.current} onClose={() => setOrg(null)} onMode={setOrg} />

      <AlertDialog
        className="cp"
        open={!!trashing}
        onOpenChange={(o) => !o && setTrashing(null)}
        title={t("Move this file to the {trash}?", { trash: t(TRASH) })}
        description={tj?.title}
        confirmLabel={moveToTrash()}
        cancelLabel={t("Keep it")}
        danger
        onConfirm={() => {
          const a = tj;
          if (!a) return;
          stepAway(a);
          trash(a, () => select(a.id));
        }}
      >
        <p className="cp-dlg-p">
          {t("The file moves to the {trash} and no longer shows in your Library. You can undo for a few seconds. After that, you can still get it back from the {trash}.", { trash: t(TRASH) })}
          {tj && <span className="lib-dlg-path">{home(tj.path)}</span>}
        </p>
      </AlertDialog>
    </main>
  );
}
