






import { AlertCircleIcon, Delete02Icon, GitMergeIcon, MoreHorizontalIcon, PlusSignIcon, SparklesIcon } from "@hugeicons/core-free-icons";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { DropdownMenu, type DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { ShimmerText } from "@/components/ui/shimmer-loader";
import { TextField } from "@/components/ui/text-field";
import { t } from "@/i18n";
import { errText, fileSrc, invoke } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { loadCategories, useApp } from "@/lib/store";
import type { Category } from "@/lib/types";
import { Icon, ProgressBar, Swap } from "@/parts";
import { openSettingsAt } from "@/shell/actions";
import { deleteCategory, mergeCategory, saveCategory, tokenText, type Edit, type Estimate, type Proposal } from "./categories";
import "./organize.css";

export type OrganizeMode = "organize" | "manage";
type Step = "intro" | "run" | "review" | "error";

const EASE_HEIGHT = [0.25, 1, 0.5, 1] as const;


const EXIT = { duration: 0.15, ease: [0.23, 1, 0.32, 1] as const };


function AutoHeight({ children }: { children: ReactNode }) {
  const inner = useRef<HTMLDivElement>(null);
  const [h, setH] = useState<number | "auto">("auto");
  const reduce = useReducedMotion();
  useLayoutEffect(() => {
    const el = inner.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setH(el.offsetHeight));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return (
    <motion.div animate={{ height: h }} initial={false} transition={reduce ? { duration: 0 } : { duration: 0.27, ease: EASE_HEIGHT }} style={{ overflow: "hidden" }}>
      <div ref={inner}>{children}</div>
    </motion.div>
  );
}

export function OrganizeDialog({ open, mode, onClose, onMode }: { open: boolean; mode: OrganizeMode; onClose: () => void; onMode: (m: OrganizeMode) => void }) {
  return mode === "manage" ? <Manage open={open} onClose={onClose} onOrganize={() => onMode("organize")} /> : <Organize open={open} onClose={onClose} />;
}



function Organize({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [step, setStep] = useState<Step>("intro");
  const [est, setEst] = useState<Estimate | null>(null);
  const [prop, setProp] = useState<Proposal | null>(null);
  const [edits, setEdits] = useState<Record<string, Edit>>({});
  const [err, setErr] = useState("");
  const [busy, setBusy] = useState(false);
  const tasks = useApp((s) => s.tasks);

  const since = useRef(0);
  const settings = useApp((s) => s.settings);


  useEffect(() => {
    if (!open) return;
    setStep("intro");
    setProp(null);
    setEdits({});
    setErr("");
    invoke<Estimate>("categorize_estimate")
      .then(setEst)
      .catch(() => setEst(null));
  }, [open, settings?.llmBaseUrl, settings?.llmModel, settings?.aiSendCovers]);

  const task = useMemo(() => {
    if (step !== "run") return null;
    const L = Object.values(tasks).filter((x) => x.kind === "categorize" && x.id > since.current);
    return L.sort((a, b) => b.id - a.id)[0] ?? null;
  }, [tasks, step]);

  const start = async () => {
    since.current = Math.max(0, ...Object.keys(tasks).map(Number));
    setStep("run");
    try {
      const p = await invoke<Proposal>("categorize_propose");
      setProp(p);
      setEdits({});
      setStep("review");
    } catch (e) {
      const m = errText(e);
      if (m === "CANCELLED") setStep("intro");
      else {
        setErr(m.replace(/^[A-Z_]+: /, ""));
        setStep("error");
      }
    }
  };

  const close = () => {
    if (step === "run" && task) invoke("task_cancel", { id: task.id }).catch(() => undefined);
    if (step === "review") invoke("categorize_discard").catch(() => undefined);
    onClose();
  };

  const kept = prop ? prop.categories.filter((c) => !edits[c.key]?.drop && !edits[c.key]?.into) : [];

  const counts = useMemo(() => {
    const m: Record<string, number> = {};
    let none = prop?.none ?? 0;
    if (!prop) return { m, none };
    const target = (k: string): string | null => {
      for (let i = 0, cur = k; i < 16; i++) {
        const e = edits[cur];
        if (e?.drop) return null;
        if (e?.into && e.into !== cur) cur = e.into;
        else return cur;
      }
      return null;
    };
    for (const c of prop.categories) {
      const to = target(c.key);
      if (to) m[to] = (m[to] ?? 0) + c.count;
      else none += c.count;
    }
    return { m, none };
  }, [prop, edits]);

  const apply = async () => {
    setBusy(true);
    try {

      const list: Edit[] = prop!.categories.map((c) => ({ ...edits[c.key], key: c.key }));
      const r = await invoke<{ categories: number; filed: number; none: number }>("categorize_apply", { edits: list });
      await loadCategories();
      onClose();
      const note = [t("{n} items filed", { n: r.filed }), r.none ? t("{n} items are still uncategorized (no confident match)", { n: r.none }) : ""].filter(Boolean).join(t(", §legacy-e795cdc2"));
      notify(t("Organized into {n} categories", { n: r.categories }), note);
    } catch (e) {
      notify(t("Couldn't apply these categories"), errText(e));
    } finally {
      setBusy(false);
    }
  };

  const title = step === "review" ? t("{n} categories", { n: kept.length }) : t("Organize library with AI");

  const footer =
    step === "intro" ? (
      <>
        <Button variant="secondary" className="cp-pill" onClick={close}>
          {t("Cancel")}
        </Button>
        {est?.hasModel ? (
          <Button className="cp-pill" icon={<Icon icon={SparklesIcon} size={14} />} disabled={!est.items} onClick={start} data-autofocus>
            {t("Start organizing")}
          </Button>
        ) : (
          <Button
            className="cp-pill"
            data-autofocus
            onClick={() => {
              onClose();
              openSettingsAt("ai");
            }}
          >
            {t("Set up AI model")}
          </Button>
        )}
      </>
    ) : step === "run" ? (
      <Button variant="secondary" className="cp-pill" onClick={close}>
        {t("Stop organizing")}
      </Button>
    ) : step === "error" ? (
      <>
        <Button variant="secondary" className="cp-pill" onClick={onClose}>
          {t("Close")}
        </Button>
        <Button className="cp-pill" onClick={start} data-autofocus>
          {t("Try again")}
        </Button>
      </>
    ) : (
      <>
        <Button variant="secondary" className="cp-pill" onClick={close}>
          {t("No thanks")}
        </Button>
        <Button className="cp-pill" disabled={!kept.length || busy} onClick={apply} data-autofocus>
          {t("Use these categories")}
        </Button>
      </>
    );

  return (
    <Dialog className="cp org-dlg" open={open} onOpenChange={(o) => !o && close()} size="md" title={title} closeLabel={t("Close")} closeOnBackdrop={step !== "run" && step !== "review"} footer={footer}>
      <AutoHeight>
        <Swap k={step}>
          {step === "intro" && <Intro est={est} />}
          {step === "run" && <Running pct={task?.pct ?? 0} note={task?.note} />}
          {step === "error" && (
            <div className="cp-note org-err" data-tone="err">
              <Icon icon={AlertCircleIcon} size={16} />
              <div className="grow">
                {t("Organizing didn't finish")}
                <small>{err}</small>
              </div>
            </div>
          )}
          {step === "review" && prop && (
            <Review
              prop={prop}
              kept={kept}
              counts={counts}
              edit={(k, e) => setEdits((E) => ({ ...E, [k]: { ...E[k], ...e, key: k } }))}
            />
          )}
        </Swap>
      </AutoHeight>
    </Dialog>
  );
}

function Intro({ est }: { est: Estimate | null }) {
  if (!est) return <div className="org-body org-wait" />;
  return (
    <div className="org-body">
      <p className="cp-dlg-p">{t("Sorts your items into a few categories by content, puts each item in one, and adds two or three tags so they're easier to find later. You can rename, merge or delete categories afterwards, and new downloads are filed automatically.")}</p>
      {!est.hasModel ? (
        <div className="cp-note" data-tone="warn">
          <Icon icon={SparklesIcon} size={16} />
          <div className="grow">
            {t("No AI model set up yet")}
            <small>{t("Use your own model service and key (DeepSeek, OpenAI, a local Ollama…). Add it in Settings › AI model")}</small>
          </div>
        </div>
      ) : !est.items ? (
        <div className="cp-note">
          <div className="grow">{est.existing ? t("You've filed every item yourself, so there's nothing for AI to organize") : t("Your library is empty. Download a few things first")}</div>
        </div>
      ) : (
        <dl className="cp-kv org-kv">
          <dt>{t("Sent to")}</dt>
          <dd>
            <span className="mono">{est.host}</span> · {est.model}
          </dd>
          <dt>{t("What's sent")}</dt>
          <dd>
            {t("Titles, descriptions and sources of {n} items", { n: est.items })}
            {est.covers > 0 && <small>{t("{n} of them say too little in text, so their thumbnails are included", { n: est.covers })}</small>}
            {est.speech > 0 && <small>{t("{n} of them say too little in text, so the start of their subtitles is included (up to 300 characters)", { n: est.speech })}</small>}
          </dd>
          <dt>{t("Usage")}</dt>
          <dd>
            {t("About {n} tokens", { n: tokenText(est.tokens) })}
            <small>{t("Charged to your own account at your model service's prices")}</small>
          </dd>
          {est.existing > 0 && (
            <>
              <dt>{t("Existing")}</dt>
              <dd>{est.userFiled ? t("Categories you made and the {n} items you filed yourself stay as they are", { n: est.userFiled }) : t("Categories you made stay. Ones AI made are reorganized")}</dd>
            </>
          )}
        </dl>
      )}
    </div>
  );
}

function Running({ pct, note }: { pct: number; note?: string }) {
  return (
    <div className="org-body org-run">
      <ProgressBar p={pct / 100} indeterminate={pct <= 0} tick={400} label={t("Organizing progress")} />
      <div className="org-run-note" aria-live="polite">
        {                                                   }
        {note && /\d/.test(note) ? note : <ShimmerText className="cp-wait">{note || t("Getting ready")}</ShimmerText>}
      </div>
      <p className="org-run-hint">{t("Closing this window cancels. Thumbnail descriptions already made are kept for next time")}</p>
    </div>
  );
}

function Covers({ samples }: { samples: { id: number; title: string; thumb?: string | null }[] }) {
  return (
    <div className="org-covers" aria-hidden>
      {samples.slice(0, 3).map((s) => (s.thumb ? <img key={s.id} src={fileSrc(s.thumb)} alt="" loading="lazy" decoding="async" /> : <span key={s.id} className="ph" />))}
      {!samples.length && <span className="ph" />}
    </div>
  );
}

function Review({
  prop,
  kept,
  counts,
  edit,
}: {
  prop: Proposal;
  kept: Proposal["categories"];
  counts: { m: Record<string, number>; none: number };
  edit: (key: string, e: Partial<Edit>) => void;
}) {
  const reduce = useReducedMotion();
  return (
    <div className="org-body">
      <p className="cp-dlg-p">
        {t("Organized {n} items. Rename a category right here, merge it into another, or remove it (its items go back to Uncategorized).", { n: prop.total })}
      </p>
      <motion.ul className="org-list" layoutScroll>
        <AnimatePresence mode="popLayout" initial={false}>
          {kept.map((c) => {
            const others = kept.filter((x) => x.key !== c.key);
            const items: DropdownMenuItem[] = [
              ...(others.length ? [{ label: t("Merge into"), icon: GitMergeIcon, submenu: others.map((o) => ({ label: o.name, onSelect: () => edit(c.key, { into: o.key }) })) }] : []),
              { label: t("Remove this category"), icon: Delete02Icon, danger: true, divider: others.length > 0, onSelect: () => edit(c.key, { drop: true }) },
            ];
            return (
              <motion.li
                key={c.key}
                layout={reduce ? false : "position"}
                className="org-row"
                exit={{ opacity: 0, scale: reduce ? 1 : 0.95, transition: EXIT }}
                transition={{ type: "spring", duration: 0.3, bounce: 0 }}
              >
                <Covers samples={c.samples} />
                <div className="org-main">
                  {c.fixed ? (
                    <b className="org-fixed">{c.name}</b>
                  ) : (
                    <NameField value={c.name} label={t("Category name")} onChange={(name) => edit(c.key, { name })} />
                  )}
                  {c.desc && <small>{c.desc}</small>}
                </div>
                <span className="org-n num">{t("{n} items§legacy-d2425bfe", { n: counts.m[c.key] ?? 0 })}</span>
                {c.fixed ? (
                  <span className="org-tag">{t("Yours")}</span>
                ) : (
                  <DropdownMenu
                    align="end"
                    aria-label={t("Category actions")}
                    items={items}
                    trigger={({ triggerProps }) => (
                      <button className="cp-round org-more" aria-label={t("Category actions")} {...triggerProps}>
                        <Icon icon={MoreHorizontalIcon} size={16} />
                      </button>
                    )}
                  />
                )}
              </motion.li>
            );
          })}
        </AnimatePresence>
      </motion.ul>
      {counts.none > 0 && <p className="org-none">{t("{n} items had no confident match and stay uncategorized. You can file them yourself later", { n: counts.none })}</p>}
    </div>
  );
}


function NameField({ value, label, onChange, placeholder }: { value: string; label: string; onChange: (v: string) => void; placeholder?: string }) {
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  const commit = () => {
    const n = v.trim();
    if (n && n !== value) onChange(n);
    else setV(value);
  };
  return (
    <TextField
      size="sm"
      aria-label={label}
      placeholder={placeholder}
      className="org-name"
      value={v}
      maxLength={24}
      onChange={(e) => setV(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          commit();
        } else if (e.key === "Escape") {
          e.stopPropagation();
          setV(value);
        }
      }}
    />
  );
}



function Manage({ open, onClose, onOrganize }: { open: boolean; onClose: () => void; onOrganize: () => void }) {
  const cats = useApp((s) => s.categories);
  const none = useApp((s) => s.uncategorized);
  const reduce = useReducedMotion();
  const [adding, setAdding] = useState("");

  const menu = (c: Category): DropdownMenuItem[] => {
    const others = cats.filter((x) => x.id !== c.id);
    return [
      ...(others.length ? [{ label: t("Merge into"), icon: GitMergeIcon, submenu: others.map((o) => ({ label: o.name, onSelect: () => mergeCategory(c, o) })) }] : []),
      { label: t("Delete category"), icon: Delete02Icon, danger: true, divider: others.length > 0, onSelect: () => deleteCategory(c) },
    ];
  };

  const add = async () => {
    const n = adding.trim();
    if (!n) return;
    if (await saveCategory(n)) setAdding("");
  };

  return (
    <Dialog
      className="cp org-dlg"
      open={open}
      onOpenChange={(o) => !o && onClose()}
      size="md"
      title={t("Manage categories")}
      closeLabel={t("Close")}
      footer={
        <>
          <Button variant="secondary" className="cp-pill" icon={<Icon icon={SparklesIcon} size={14} />} onClick={onOrganize}>
            {t("Reorganize")}
          </Button>
          <Button className="cp-pill" onClick={onClose} data-autofocus>
            {t("Done§legacy-c0b3fbff")}
          </Button>
        </>
      }
    >
      <div className="org-body">
        <p className="cp-dlg-p">{t("Renaming, merging and deleting take effect right away. Items in a deleted category go back to Uncategorized.")}</p>
        <motion.ul className="org-list" layoutScroll>
          <AnimatePresence mode="popLayout" initial={false}>
            {cats.map((c) => (
              <motion.li
                key={c.id}
                layout={reduce ? false : "position"}
                className="org-row"
                exit={{ opacity: 0, scale: reduce ? 1 : 0.95, transition: EXIT }}
                transition={{ type: "spring", duration: 0.3, bounce: 0 }}
              >
                <div className="org-main">
                  <NameField value={c.name} label={t("Category name")} onChange={(name) => saveCategory(name, c.id)} />
                  {c.desc && <small>{c.desc}</small>}
                </div>
                <span className="org-n num">{t("{n} items§legacy-d2425bfe", { n: c.count })}</span>
                <DropdownMenu
                  align="end"
                  aria-label={t("Category actions")}
                  items={menu(c)}
                  trigger={({ triggerProps }) => (
                    <button className="cp-round org-more" aria-label={t("Category actions")} {...triggerProps}>
                      <Icon icon={MoreHorizontalIcon} size={16} />
                    </button>
                  )}
                />
              </motion.li>
            ))}
          </AnimatePresence>
          <li className="org-row org-add">
            <div className="org-main">
              <TextField
                size="sm"
                aria-label={t("New category name")}
                placeholder={t("New category name, press Return to add")}
                prefix={<Icon icon={PlusSignIcon} size={14} />}
                value={adding}
                maxLength={24}
                onChange={(e) => setAdding(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    add();
                  }
                }}
              />
            </div>
          </li>
        </motion.ul>
        {none > 0 && <p className="org-none">{t("{n} items are still uncategorized", { n: none })}</p>}
      </div>
    </Dialog>
  );
}
