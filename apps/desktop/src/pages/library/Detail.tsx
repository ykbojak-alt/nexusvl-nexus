



import {
  AiBrain01Icon,
  ArrowDown01Icon,
  Cancel01Icon,
  ClapperboardIcon,
  Delete02Icon,
  Download04Icon,
  File01Icon,
  FolderCodeIcon,
  Folder01Icon,
  Link01Icon,
  MoreHorizontalIcon,
  PlayIcon,
  PlusSignIcon,
  SparklesIcon,
  SquareArrowUpRight02Icon,
} from "@hugeicons/core-free-icons";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DropdownMenu } from "@/components/ui/dropdown-menu";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Select } from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { TextField } from "@/components/ui/text-field";
import { t } from "@/i18n";
import { fileSrc, invoke, native, platform, errText } from "@/lib/bridge";
import { bare, home } from "@/lib/format";
import { getPref, setPref } from "@/lib/prefs";
import { notify } from "@/lib/notify";
import { go } from "@/lib/route";
import { useApp } from "@/lib/store";
import { Collapse, Icon, IconSwap, TipIcon } from "@/parts";
import { addTag, copyLink, moveToTrash, openFile, openProject, openSnapshot, openSource, redownload, removeTag, REVEAL, revealFile, revealProject, shareToAI, useOp } from "./act";
import { Convert } from "./Convert";
import { fetchAsset, knownAsset } from "./data";
import { setCategory } from "./categories";
import { SourceBadge } from "./SourceBadge";
import { Cover } from "./Grid";
import { ConcatOp } from "./Steps";
import { assetMenu, type Tool } from "./menu";
import { fullTime, isAudio, isImage, isMedia, isSite, isVideo, isWeb, placeOf, sitePages, sourceUrl, type Asset } from "./model";
import { Subtitle } from "./Subtitle";
import { Trim } from "./Trim";

const EASE = [0.23, 1, 0.32, 1] as const;

export type DetailProps = {
  a: Asset;

  instant: boolean;
  tool: Tool;
  onTool: (t: Tool) => void;
  onAskTrash: (a: Asset) => void;
  onAskRemove: (a: Asset) => void;

  onOpenAsset: (id: number) => void;

  openTools?: number;

  onClose?: () => void;
};



const SWAP = {
  hide: { opacity: 0 },
  show: (instant: boolean) => ({ opacity: 1, transition: { duration: instant ? 0 : 0.12, ease: EASE } }),
  gone: (instant: boolean) => ({ opacity: 0, transition: { duration: instant ? 0 : 0.12, ease: EASE } }),
};

export function Detail(p: DetailProps) {
  const { a } = p;
  return (
    <AnimatePresence mode="popLayout" initial={false} custom={p.instant}>
      <motion.div key={a.id} className="cp-dcard lib-dcard" custom={p.instant} variants={SWAP} initial="hide" animate="show" exit="gone">
        {p.onClose && (
          <div className="cp-dclose">
            <TipIcon size="sm" variant="secondary" icon={Cancel01Icon} label={t("Close details")} onClick={p.onClose} />
          </div>
        )}
        <Preview a={a} />
        <div className="cp-dtitle lib-dtitle">{a.title}</div>
        <div className="lib-src-line">
          <SourceBadge a={a} size="md" />
        </div>
        {a.desc && <p className="cp-desc lib-desc">{a.desc}</p>}
        {!a.exists && (
          <div className="cp-note lib-missing" data-tone="err">
            <svg width="16" height="16" viewBox="0 0 18 18" fill="none" aria-hidden>
              <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" />
              <path d="M9 5.6v4" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
              <circle cx="9" cy="12.3" r="1" fill="currentColor" />
            </svg>
            <div className="grow">
              {t("File is missing")}
              {                              }
              <small>{t("It was at {path}. It may have been moved or deleted.", { path: home(a.path) })}</small>
            </div>
          </div>
        )}
        <Actions {...p} />

        <Section id="info" title={t("Info")}>
          <Info a={a} onOpenAsset={p.onOpenAsset} />
          <Tags a={a} />
        </Section>
        {a.exists && (isMedia(a) || isImage(a)) && (
          <Section id="tools" title={isImage(a) ? t("Convert format") : t("Tools")} openSignal={p.openTools}>
            {isVideo(a) && <ConcatOp a={a} />}
            {isMedia(a) && (
              <SegmentedControl
                aria-label={t("Tools")}
                size="sm"
                fullWidth
                className="lib-tools"
                value={p.tool}
                onChange={(v) => p.onTool(v as Tool)}
                options={[
                  { value: "convert", label: t("Convert§legacy-0b0d6cb3") },
                  { value: "subtitle", label: t("Subtitles") },
                  { value: "trim", label: t("Trim") },
                ]}
              />
            )}
            {                                                      }
            {!isMedia(a) || p.tool === "convert" ? <Convert a={a} /> : p.tool === "subtitle" ? <Subtitle a={a} /> : <Trim a={a} />}
          </Section>
        )}
      </motion.div>
    </AnimatePresence>
  );
}





const STALL_MS = 4000;



function useMediaSrc(path: string, want: boolean): string {
  const direct = platform !== "linux" || !native;
  const [src, setSrc] = useState("");
  useEffect(() => {
    if (direct || !want) return;
    let live = true;
    setSrc("");
    invoke<string>("media_src", { path })
      .then((u) => live && setSrc(u))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [direct, want, path]);
  return direct ? fileSrc(path) : src;
}

function Preview({ a }: { a: Asset }) {
  const [play, setPlay] = useState(false);
  const [bad, setBad] = useState(false);
  const media = useRef<HTMLMediaElement | null>(null);
  const keep = (el: HTMLMediaElement | null) => {
    media.current = el;
  };
  const canPlay = a.exists && (isVideo(a) || isAudio(a));
  const src = useMediaSrc(a.path, play);
  useEffect(() => {
    if (!play || bad) return;
    const timer = window.setTimeout(() => {
      const m = media.current;
      if (m && m.readyState < HTMLMediaElement.HAVE_CURRENT_DATA) setBad(true);
    }, STALL_MS);
    return () => window.clearTimeout(timer);
  }, [play, bad]);
  return (
    <div className="cp-preview lib-preview" data-kind={a.type} data-gone={!a.exists || undefined} data-playing={(play && !bad) || undefined}>
      {play && isVideo(a) && !bad ? (

        <video ref={keep} src={src || undefined} controls autoPlay playsInline onError={() => setBad(true)} />
      ) : (
        <Cover a={a} bars={44} />
      )}
      {play && isAudio(a) && !bad && <audio ref={keep} className="lib-audio" src={src || undefined} controls autoPlay onError={() => setBad(true)} />}
      {canPlay && !play && (
        <button className="cp-play lib-play" aria-label={t("Play here")} title="" onClick={() => setPlay(true)}>
          <Icon icon={PlayIcon} size={15} />
        </button>
      )}
      {!play && a.dur && <span className="dur">{a.dur}</span>}
      {bad && (
        <div className="lib-unplayable">
          <span>{t("This file can't play here")}</span>
          <Button size="sm" variant="secondary" className="cp-pill" onClick={() => openFile(a)}>
            {t("Open with default app")}
          </Button>
        </div>
      )}
    </div>
  );
}



function Actions({ a, onAskTrash, onAskRemove, onTool }: DetailProps) {
  const url = sourceUrl(a);
  const more = (
    <DropdownMenu
      align="end"
      aria-label={t("More actions for this item")}
      items={assetMenu(a, { askTrash: onAskTrash, askRemove: onAskRemove, tool: (_x, tl) => onTool(tl) })}
      trigger={({ triggerProps }) => <TipIcon size="sm" variant="secondary" icon={MoreHorizontalIcon} label={t("More")} {...triggerProps} />}
    />
  );
  if (!a.exists)
    return (
      <div className="cp-dactions">
        {url && (
          <Button size="sm" className="cp-pill" icon={<Icon icon={Download04Icon} size={14} />} onClick={() => redownload(a)}>
            {t("Download again")}
          </Button>
        )}
        {url && <TipIcon size="sm" variant="secondary" icon={Link01Icon} label={t("Copy source link")} onClick={() => copyLink(a)} />}
        <span className="end">
          <Button variant="ghost" size="sm" icon={<Icon icon={Delete02Icon} size={14} />} onClick={() => onAskRemove(a)}>
            {t("Remove from Library")}
          </Button>
        </span>
      </div>
    );
  return (
    <div className="cp-dactions">
      <TipIcon size="sm" variant="secondary" icon={SquareArrowUpRight02Icon} label={isWeb(a) ? t("Open in browser§legacy-bfcf57d4") : t("Open with default app")} onClick={() => openFile(a)} />
      <TipIcon size="sm" variant="secondary" icon={Folder01Icon} label={t(REVEAL)} onClick={() => revealFile(a)} />
      {/* Video only: the editor wraps the file as screen.mp4, so an audio-only
          asset would produce a broken project (CODEX F-4). Audio editing in the
          editor is a separate feature; the backend still accepts audio. */}
      {isVideo(a) && <OpenInEditor a={a} />}
      {isSite(a) && <SiteButtons a={a} />}
      {!isImage(a) && !isWeb(a) && <ShareButton a={a} />}
      {url && <TipIcon size="sm" variant="secondary" icon={Link01Icon} label={t("Copy source link")} onClick={() => copyLink(a)} />}
      {more}
      <span className="end">
        <Button variant="ghost" size="sm" icon={<Icon icon={Delete02Icon} size={14} />} onClick={() => onAskTrash(a)}>
          {moveToTrash()}
        </Button>
      </span>
    </div>
  );
}


function OpenInEditor({ a }: { a: Asset }) {
  const [busy, setBusy] = useState(false);
  const open = async () => {
    if (busy) return;
    setBusy(true);
    try {
      // Backend (W-070.9) wraps the asset's file into an editor project and
      // returns { projectId, dir }; we then open it in the editor.
      const r = await invoke<{ projectId: string } | string>("editor_project_from_asset", { assetId: a.id });
      const projectId = typeof r === "string" ? r : r?.projectId;
      if (!projectId) throw new Error("no project id");
      go("editor", { projectId });
    } catch (e) {
      notify(t("Couldn't open in editor"), errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <TipIcon
      size="sm"
      variant="secondary"
      label={busy ? t("Opening in editor…") : t("Open in editor")}
      aria-busy={busy || undefined}
      icon={
        <IconSwap k={busy ? "busy" : "idle"}>
          {busy ? <Spinner size={14} /> : <Icon icon={ClapperboardIcon} size={16} />}
        </IconSwap>
      }
      onClick={() => void open()}
    />
  );
}


function SiteButtons({ a }: { a: Asset }) {
  const [snap, setSnap] = useState<string | null>(null);
  const [dir, setDir] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    setSnap(null);
    setDir(null);
    invoke<string | null>("site_snapshot", { id: a.id })
      .then((p) => live && setSnap(p))
      .catch(() => undefined);
    invoke<string | null>("site_project_dir", { id: a.id })
      .then((d) => live && setDir(d))
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [a.id]);
  return (
    <>
      {snap && <TipIcon size="sm" variant="secondary" icon={File01Icon} label={t("Open snapshot (for when the site's own code can't be replayed)")} onClick={() => openSnapshot(snap)} />}
      {dir && (
        <>
          <TipIcon size="sm" variant="secondary" icon={AiBrain01Icon} label={t("Preview AI-rebuilt project")} onClick={() => openProject(a)} />
          <TipIcon size="sm" variant="secondary" icon={FolderCodeIcon} label={t("Show AI-rebuilt project in Finder")} onClick={() => revealProject(dir)} />
        </>
      )}
    </>
  );
}


function ShareButton({ a }: { a: Asset }) {
  const op = useOp(a.id, "share");
  const busy = op?.st === "run";
  return (
    <TipIcon
      size="sm"
      variant="secondary"
      label={busy ? t("Preparing {pct}%", { pct: Math.round(op?.p ?? 0) }) : t("Send to AI: copies the transcript and key frames")}
      aria-busy={busy || undefined}
      icon={
        <IconSwap k={busy ? "busy" : "idle"}>
          {busy ? <Spinner size={14} /> : <Icon icon={AiBrain01Icon} size={16} />}
        </IconSwap>
      }
      onClick={() => !busy && shareToAI(a)}
    />
  );
}



function Section({ id, title, openSignal, children }: { id: string; title: string; openSignal?: number; children: ReactNode }) {
  const [open, setOpen] = useState(() => getPref(`lsec:${id}`, true));
  useEffect(() => {
    if (openSignal) setOpen(true);
  }, [openSignal]);
  const toggle = () =>
    setOpen((v) => {
      setPref(`lsec:${id}`, !v);
      return !v;
    });
  return (
    <section className="cp-dsec" data-open={open || undefined}>
      <div className="cp-dsec-h">
        <button className="t" aria-expanded={open} onClick={toggle}>
          {title}
          <Icon icon={ArrowDown01Icon} size={14} className="chev" />
        </button>
      </div>
      <Collapse open={open}>
        <div className="cp-dsec-b">{children}</div>
      </Collapse>
    </section>
  );
}



function Info({ a, onOpenAsset }: { a: Asset; onOpenAsset: (id: number) => void }) {
  const url = sourceUrl(a);
  const parent = useParent(a.parent_id ?? null);
  const cats = useApp((s) => s.categories);
  return (
    <dl className="cp-kv lib-kv">
      {cats.length > 0 && (
        <>
          <dt className="lib-cat-dt">{t("Category")}</dt>
          <dd className="lib-cat-dd">
            <CategorySelect a={a} />
          </dd>
        </>
      )}
      <dt>{t("Source")}</dt>
      <dd>
        {url ? (
          <button className="lib-src" title={t("Open {url} in your browser", { url })} onClick={() => openSource(a)}>
            {bare(url)}
          </button>
        ) : (
          <span className="lib-muted">{t("Local file")}</span>
        )}
      </dd>
      <dt>{isSite(a) ? t("Pages§legacy-560630ba") : t("Format")}</dt>
      <dd>{isSite(a) ? sitePages(a) : a.fmt || "—"}</dd>
      {a.res && a.res !== "—" && (
        <>
          <dt>{isImage(a) ? t("Dimensions") : t("Resolution")}</dt>
          <dd className="num">{a.res}</dd>
        </>
      )}
      {a.dur && (
        <>
          <dt>{t("Duration")}</dt>
          <dd className="num">{a.dur}</dd>
        </>
      )}
      <dt>{t("Size")}</dt>
      <dd className="num">{a.size}</dd>
      <dt>{isWeb(a) ? t("Saved") : t("Downloaded§legacy-a9694d4c")}</dt>
      <dd className="num">{fullTime(a.created_at) || a.when}</dd>
      <dt>{t("Location")}</dt>
      <dd>
        {a.exists ? (
          <button className="lib-place" title={t("{action}: {path}", { action: t(REVEAL), path: home(a.path) })} onClick={() => revealFile(a)}>
            {placeOf(a.path)}
          </button>
        ) : (
          <span className="lib-muted" title={home(a.path)}>
            {placeOf(a.path)}
          </span>
        )}
        {a.type === "video" && (
          <button className="lib-play" title={t("Open in player")} onClick={() => onOpenAsset(a.id)}>
            <Icon icon={PlayIcon} size={14} />
          </button>
        )}
      </dd>
      {parent && (
        <>
          <dt>{t("Original§legacy-4366f8ee")}</dt>
          <dd>
            <button className="lib-place" title={t("Show the original")} onClick={() => onOpenAsset(parent.id)}>
              {parent.title}
            </button>
          </dd>
        </>
      )}
    </dl>
  );
}


function CategorySelect({ a }: { a: Asset }) {
  const cats = useApp((s) => s.categories);
  const [v, setV] = useState(a.category_id != null ? String(a.category_id) : "");
  useEffect(() => setV(a.category_id != null ? String(a.category_id) : ""), [a.id, a.category_id]);
  return (
    <Select
      size="sm"
      aria-label={t("Category")}
      className="lib-cat-select"
      value={v}
      onChange={(x) => {
        setV(x);
        setCategory([a.id], x ? Number(x) : null);
      }}
      options={[...cats.map((c) => ({ value: String(c.id), label: c.name })), { value: "", label: t("Uncategorized") }]}
    />
  );
}


function useParent(id: number | null): Asset | null {
  const [p, setP] = useState<Asset | null>(() => (id != null ? (knownAsset(id) ?? null) : null));
  useEffect(() => {
    if (id == null) return setP(null);
    const k = knownAsset(id);
    if (k) return setP(k);
    let live = true;
    fetchAsset(id).then((x) => live && setP(x));
    return () => {
      live = false;
    };
  }, [id]);
  return p;
}




function Tags({ a }: { a: Asset }) {
  const [tags, setTags] = useState(a.tags);
  const [adding, setAdding] = useState(false);
  const [text, setText] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const plus = useRef<HTMLButtonElement>(null);

  const closed = useRef(false);
  const sig = a.tags.join("\n");
  useEffect(() => setTags(a.tags), [a.id, sig]); // eslint-disable-line react-hooks/exhaustive-deps

  const done = (keep: boolean) => {
    if (closed.current) return;
    closed.current = true;
    const name = text.trim();
    setAdding(false);
    setText("");
    if (keep && name && !tags.includes(name)) {
      setTags((L) => [...L, name]);
      addTag({ ...a, tags }, name).then((r) => r && setTags(r));
    }
    requestAnimationFrame(() => plus.current?.focus({ preventScroll: true }));
  };

  return (
    <div className="cp-tags lib-tags">
      {tags.map((tag) => (
        <Badge
          key={tag}
          size="md"
          className="lib-tag"
          data-ai={a.ai_tags?.includes(tag) || undefined}
          title={a.ai_tags?.includes(tag) ? t("Tag added by AI") : undefined}
          icon={a.ai_tags?.includes(tag) ? <Icon icon={SparklesIcon} size={11} /> : undefined}
        >
          {tag}
          <button
            className="x"
            aria-label={t("Remove tag “{tag}”", { tag })}
            onClick={() => {
              setTags((L) => L.filter((x) => x !== tag));
              removeTag(a, tag).then((r) => r && setTags(r));
            }}
          >
            <Icon icon={Cancel01Icon} size={10} stroke={2.2} />
          </button>
        </Badge>
      ))}
      {adding ? (
        <TextField
          ref={input}
          size="sm"
          autoFocus
          aria-label={t("New tag")}
          placeholder={t("Tag name, press Return to add")}
          className="lib-tagin"
          value={text}
          maxLength={24}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              done(true);
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              done(false);
            }
          }}
          onBlur={() => done(true)}
        />
      ) : (
        <Button
          ref={plus}
          variant="ghost"
          size="sm"
          className="lib-tagadd"
          icon={<Icon icon={PlusSignIcon} size={13} />}
          onClick={() => {
            closed.current = false;
            setAdding(true);
          }}
        >
          {t("Tag")}
        </Button>
      )}
    </div>
  );
}
