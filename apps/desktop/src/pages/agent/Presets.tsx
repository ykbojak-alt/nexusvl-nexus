// 「预设」：把常做的几步存下来（set_presets），AI 助手也能按名字用。
// 每张卡片：步骤（NexusVL 看不懂的那一步提前说清楚，preset_check）、「移动到指定文件夹」选文件夹（pick_folder）、
// 「AI 助手也能用」开关、试运行（选一个素材，preset_trial，每一步的结果从 preset_step 事件来）。
// 动效：卡片加进来和删掉照下载列表（c1、c3）；试运行时一步做完描线画勾（配方 e3，进来时已经完成的直接显示）；
// 进行中的那一步是 opacity 脉冲（配方 m4）；试运行的结果那一行出现用 Collapse，状态变化用 Swap（配方 g3）。
// 试运行中可以「取消」（task_cancel）：取消以后那一行用 Collapse 收起，步骤回到平时的图标。
import {
  Alert02Icon,
  CheckmarkCircle02Icon,
  Delete02Icon,
  Edit02Icon,
  MoreHorizontalIcon,
  PlayIcon,
  PlusSignIcon,
  SparklesIcon,
} from "@hugeicons/core-free-icons";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { useEffect, useRef, useState, type Ref } from "react";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { DropdownMenu } from "@/components/ui/dropdown-menu";
import { EmptyState } from "@/components/ui/empty-state";
import { IconButton } from "@/components/ui/icon-button";
import { Select } from "@/components/ui/select";
import { Spinner } from "@/components/ui/spinner";
import { Switch } from "@/components/ui/switch";
import { TextField } from "@/components/ui/text-field";
import { t, tx } from "@/i18n";
import { errText } from "@/lib/bridge";
import { useDelayed } from "@/lib/hooks";
import { notify } from "@/lib/notify";
import { go } from "@/lib/route";
import { getState, useApp } from "@/lib/store";
import type { Preset } from "@/lib/types";
import { Collapse, Icon, Swap, TipIcon } from "@/parts";
import {
  cancelTrial,
  dropTrial,
  loadTrialAssets,
  pickFolder,
  removePreset,
  renameTrial,
  savePresets,
  startTrial,
  useKnownSteps,
  useTrials,
  useTrialSteps,
  type Trial,
} from "./act";
import { isDownload, isMove, joinSentences, pickDir, shortPath, STEP_OPTS, stepIcon, stepLabel, type AgentInfo, type AssetLite, type StepResult } from "./model";

const SPRING = { type: "spring", duration: 0.4, bounce: 0 } as const;
const EXIT = { duration: 0.15, ease: [0.23, 1, 0.32, 1] } as const;

export function Presets({ ref, info }: { ref?: Ref<HTMLElement>; info: AgentInfo | null }) {
  const presets = useApp((s) => s.presets);
  const trials = useTrials();
  const stepsByTask = useTrialSteps();
  const known = useKnownSteps(presets.flatMap((p) => p.steps));
  const reduce = useReducedMotion();
  const [editing, setEditing] = useState<number | "new" | null>(null);
  const [trial, setTrial] = useState<{ p: Preset; items: AssetLite[] } | null>(null);
  const [loadingTrial, setLoadingTrial] = useState<string | null>(null);
  const trialSlow = useDelayed(loadingTrial != null, 300);

  const openTrial = (p: Preset) => {
    setLoadingTrial(p.name);
    loadTrialAssets()
      .then((items) => {
        if (items.length) setTrial({ p, items });
        else notify(t("No video or audio in the Library yet"), t("Download one first, then come back for a test run"));
      })
      .catch((e) => notify(t("Couldn't load the Library§legacy-54f1e8c1"), errText(e)))
      .finally(() => setLoadingTrial(null));
  };

  const update = (name: string, patch: Partial<Preset>) => savePresets(getState().presets.map((p) => (p.name === name ? { ...p, ...patch } : p)));

  return (
    <section className="cp-sec" ref={ref} id="presets">
      <div className="cp-sec-h">
        <h2>{t("Presets")}</h2>
        <span className="end">
          <Button variant="secondary" size="sm" className="cp-pill" icon={<Icon icon={PlusSignIcon} size={14} />} onClick={() => setEditing("new")}>
            {t("New§legacy-50ef2f4c")}
          </Button>
        </span>
        <p className="wide">{t("Save steps you do often and run them in one click. AI assistants can use them by name too")}</p>
      </div>
      {presets.length ? (
        <div className="cp-presets">
          <AnimatePresence mode="popLayout" initial={false}>
            {presets.map((p, k) => {
              const trial = trials[p.name];
              return (
                <motion.article
                  key={p.name}
                  layout="position"
                  className="cp-preset"
                  initial={{ opacity: 0, y: reduce ? 0 : -8 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={{ opacity: 0, scale: reduce ? 1 : 0.95, transition: EXIT }}
                  transition={SPRING}
                >
                  <div className="cp-preset-h">
                    <h3>{p.name}</h3>
                    <DropdownMenu
                      align="end"
                      aria-label={t("More actions for preset “{name}”", { name: p.name })}
                      items={[
                        { label: t("Edit…"), icon: Edit02Icon, onSelect: () => setEditing(k) },
                        { label: t("Test run…"), icon: PlayIcon, disabled: trial?.st === "run", onSelect: () => openTrial(p) },
                        { label: t("Delete"), icon: Delete02Icon, danger: true, divider: true, onSelect: () => removePreset(p.name) },
                      ]}
                      trigger={({ triggerProps }) => <IconButton icon={MoreHorizontalIcon} label={t("More")} size="sm" title="" {...triggerProps} />}
                    />
                  </div>
                  <PresetSteps p={p} results={trial?.task != null ? stepsByTask[trial.task] : undefined} known={known} info={info} onPickDir={() => chooseDir(p, info)} />
                  <Collapse open={!!trial}>{trial && <TrialNote name={p.name} trial={trial} />}</Collapse>
                  <div className="cp-preset-f">
                    <Switch size="sm" label={t("AI assistants can use it")} checked={p.agent} onChange={(e) => update(p.name, { agent: e.target.checked })} />
                    <Button
                      variant="secondary"
                      size="sm"
                      className="cp-pill"
                      icon={<Icon icon={PlayIcon} size={14} />}
                      loading={trial?.st === "run" || (trialSlow && loadingTrial === p.name)}
                      onClick={() => openTrial(p)}
                    >
                      {trial?.st === "run" ? t("Running test") : t("Test run")}
                    </Button>
                  </div>
                </motion.article>
              );
            })}
          </AnimatePresence>
        </div>
      ) : (
        <div className="cp-pane cp-pane-empty">
          <EmptyState
            bare
            icon={SparklesIcon}
            title={t("No presets yet")}
            text={t("Combine the download and processing steps you use often, like “Download 1080p → Remove audio → Convert to WebM”")}
            action={
              <Button variant="secondary" size="sm" className="cp-pill" icon={<Icon icon={PlusSignIcon} size={14} />} onClick={() => setEditing("new")}>
                {t("New preset")}
              </Button>
            }
          />
        </div>
      )}
      <Editor editing={editing} info={info} onClose={() => setEditing(null)} />
      <TrialDialog trial={trial} onClose={() => setTrial(null)} known={known} />
    </section>
  );
}

function chooseDir(p: Preset, info: AgentInfo | null) {
  pickFolder(t("Where should “{name}” put files?", { name: p.name })).then((d) => {
    if (!d) return;
    savePresets(getState().presets.map((x) => (x.name === p.name ? { ...x, dir: d } : x)));
    notify(t("Folder set"), shortPath(d, info));
  });
}

/* ---------------- 步骤 ---------------- */

type StepView = "idle" | "now" | "done" | "err" | "skip";

/** 用 .cp-steps / .cp-step 的样子（和下载详情的步骤时间线一样）；平时每一步是它的图标，试运行时换成状态 */
function PresetSteps({
  p,
  results,
  known,
  info,
  onPickDir,
}: {
  p: Preset;
  results?: Record<number, StepResult>;
  known: (s: string) => boolean | undefined;
  info: AgentInfo | null;
  onPickDir: () => void;
}) {
  // 这次打开页面以后才做完的那一步画一次勾；进来时已经做完的直接显示（配方 e3）
  const prev = useRef<Record<number, StepView> | null>(null);
  const fresh = useRef<Record<number, number>>({});
  const views = p.steps.map((_, j): StepView => {
    const r = results?.[j];
    return !r ? "idle" : r.status === "run" ? "now" : r.status === "ok" ? "done" : r.status === "err" ? "err" : "skip";
  });
  const now = Date.now();
  const last = useRef(0);
  if (prev.current) {
    const just = views.map((v, j) => v === "done" && prev.current![j] !== "done");
    // 一下子做完好几步，或者离上一步做完不到 300ms：直接显示终态，不排队画勾（配方 e3「快任务跳过」）
    const quick = just.filter(Boolean).length > 1 || now - last.current < 300;
    just.forEach((on, j) => {
      if (!on) return;
      if (!quick) fresh.current[j] = now + 600;
      last.current = now;
    });
  }
  useEffect(() => {
    prev.current = Object.fromEntries(views.map((v, j) => [j, v]));
  });

  return (
    <ol className="cp-steps cp-psteps">
      {p.steps.map((s, j) => {
        const v = views[j];
        const r = results?.[j];
        const go = (fresh.current[j] ?? 0) > now;
        const bad = known(s) === false;
        return (
          <li key={j} className="cp-step" data-s={v} data-bad={(bad && v === "idle") || undefined}>
            <span className="ico" aria-hidden>
              {bad && v === "idle" ? <Icon icon={Alert02Icon} size={16} /> : <StepGlyph v={v} step={s} fresh={go} />}
            </span>
            <div className="body">
              <div className="label">{stepLabel(s)}</div>
              {r && (r.output || r.detail || r.status === "skip" || r.status === "err") && (
                <div className="sub">
                  {r.status === "ok" ? (r.output ? "→ " + shortPath(r.output, info) : r.detail) : r.status === "run" ? r.detail : r.detail || (r.status === "skip" ? t("Skipped") : t("Didn't work"))}
                </div>
              )}
              {bad && !r && <div className="sub warn">{t("NexusVL doesn't understand this step and will skip it")}</div>}
              {pickDir(s) && (
                <div className="sub">
                  {p.dir ? t("Goes to {path}", { path: shortPath(p.dir, info) }) : t("No folder chosen yet, files go to ~/NexusVL")}
                  {" · "}
                  <button className="cp-link" onClick={onPickDir}>
                    {p.dir ? t("Change§legacy-7f1f53dd") : t("Choose folder")}
                  </button>
                </div>
              )}
            </div>
          </li>
        );
      })}
    </ol>
  );
}

function StepGlyph({ v, step, fresh }: { v: StepView; step: string; fresh: boolean }) {
  if (v === "idle") return <Icon icon={stepIcon(step)} size={16} />;
  return (
    <svg viewBox="0 0 18 18" width="18" height="18" fill="none">
      {v === "done" && (
        <>
          <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" pathLength={100} className={`cp-draw${fresh ? " go" : ""}`} />
          <path d="M5.9 9.2l2.1 2.1 4.1-4.4" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" pathLength={100} className={`cp-draw${fresh ? " go late" : ""}`} />
        </>
      )}
      {v === "now" && (
        <>
          <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeOpacity=".35" strokeWidth="1.5" />
          <circle className="cp-pulse" cx="9" cy="9" r="3.4" fill="currentColor" />
        </>
      )}
      {v === "skip" && (
        <>
          <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" strokeDasharray="2.2 2.4" />
          <path d="M6 9h6" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
        </>
      )}
      {v === "err" && (
        <>
          <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" />
          <path d="M9 5.6v4" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
          <circle cx="9" cy="12.3" r="1" fill="currentColor" />
        </>
      )}
    </svg>
  );
}

/** 试运行的结果那一行：进行中、完成（生成了几个文件，能去素材库看）、没走完 */
function TrialNote({ name, trial }: { name: string; trial: Trial }) {
  return (
    <Swap k={trial.st} className="cp-trialnote">
      {trial.st === "run" ? (
        <div className="cp-note" data-tone="wait">
          <Spinner size={15} />
          <div className="grow">
            {t("Test run in progress")}
            {trial.asset && <small>{tx("Using “{asset}”. New files go into the Library and the original stays as it is", { asset: trial.asset })}</small>}
          </div>
          <Button variant="ghost" size="sm" disabled={trial.task == null || trial.stopping} onClick={() => cancelTrial(name)}>
            {trial.stopping ? t("Canceling") : t("Cancel")}
          </Button>
        </div>
      ) : trial.st === "ok" ? (
        <div className="cp-note" data-tone="ok">
          <Icon icon={CheckmarkCircle02Icon} size={16} />
          <div className="grow">
            {t("Test run finished")}
            <small>{trial.outputs ? t("Made {n} files", { n: trial.outputs }) : t("Every step finished")}</small>
          </div>
          {trial.outputs && trial.assetId != null ? (
            <Button variant="secondary" size="sm" className="cp-pill" onClick={() => go("library", { asset: trial.assetId! })}>
              {t("View in Library§legacy-7dab074e")}
            </Button>
          ) : null}
          <TipIcon size="sm" icon={Delete02Icon} label={t("Clear this result")} onClick={() => dropTrial(name)} />
        </div>
      ) : (
        <div className="cp-note" data-tone="err">
          <Icon icon={Alert02Icon} size={16} />
          <div className="grow">
            {t("Test run didn't finish")}
            {trial.err && <small>{trial.err}</small>}
          </div>
          <TipIcon size="sm" icon={Delete02Icon} label={t("Clear this result")} onClick={() => dropTrial(name)} />
        </div>
      )}
    </Swap>
  );
}

/* ---------------- 新建 / 编辑 ---------------- */

// 存下来的是步骤的中文原文（不翻译），显示用 stepLabel
const NEW_STEPS = ["下载最高画质", "转为 MP4"];

function Editor({ editing, info, onClose }: { editing: number | "new" | null; info: AgentInfo | null; onClose: () => void }) {
  const presets = useApp((s) => s.presets);
  const open = editing != null;
  const [name, setName] = useState("");
  const [steps, setSteps] = useState<string[]>([]);
  const [dir, setDir] = useState<string | null>(null);
  const known = useKnownSteps(steps);

  // 打开时按要编辑的预设（或新建的默认两步）填好；关上时不清，退场动画里还是原来的内容
  const [shownFor, setShownFor] = useState<number | "new" | null>(null);
  if (open && editing !== shownFor) {
    setShownFor(editing);
    const p = editing === "new" ? null : presets[editing];
    setName(p?.name ?? "");
    setSteps(p ? p.steps.slice() : NEW_STEPS.slice());
    setDir(p?.dir ?? null);
  }
  if (!open && shownFor !== null) setShownFor(null);

  const idx = typeof editing === "number" ? editing : -1;
  const clean = name.trim();
  const dup = presets.some((p, i) => p.name === clean && i !== idx);
  const can = !!clean && !dup && steps.length > 0;

  const save = () => {
    if (!can) return;
    const d = steps.some(pickDir) ? dir : null;
    const list = presets.slice();
    if (idx < 0) list.push({ name: clean, steps, agent: true, ...(d ? { dir: d } : {}) });
    else {
      const old = list[idx];
      renameTrial(old.name, clean);
      const { dir: _old, ...rest } = old;
      list[idx] = { ...rest, name: clean, steps, ...(d ? { dir: d } : {}) };
    }
    savePresets(list);
    notify(
      idx < 0 ? t("Saved preset “{name}”", { name: clean }) : t("Updated preset “{name}”", { name: clean }),
      steps.some((s) => known(s) === false) ? t("NexusVL doesn't understand some steps and will skip them") : t("Next time it's one click"),
    );
    onClose();
  };

  const setStep = (i: number, v: string) => setSteps((L) => L.map((x, k) => (k === i ? v : x)));

  return (
    <Dialog
      className="cp"
      size="md"
      open={open}
      onOpenChange={(o) => !o && onClose()}
      title={editing === "new" || shownFor === "new" ? t("New preset") : t("Edit preset")}
      description={t("Pick steps in order, then run them in one click")}
      closeLabel={t("Close")}
      footer={
        <>
          <Button variant="secondary" className="cp-pill" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button className="cp-pill" disabled={!can} onClick={save}>
            {t("Save preset")}
          </Button>
        </>
      }
    >
      <div className="cp-editor">
        <TextField
          label={t("Name")}
          placeholder={t("e.g. RedNote clips")}
          value={name}
          error={dup ? t("There's already a preset with this name") : undefined}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && !e.nativeEvent.isComposing && save()}
          data-autofocus
        />
        <div className="cp-editor-steps">
          <div className="lbl">{t("Steps")}</div>
          <ol>
            {steps.map((s, i) => {
              const bad = known(s) === false;
              const opts = STEP_OPTS.includes(s) ? STEP_OPTS : [s, ...STEP_OPTS];
              return (
                <li key={i}>
                  <span className="n num">{i + 1}</span>
                  {/* 值是存下来的原文，显示的是界面语言 */}
                  <Select
                    size="sm"
                    aria-label={t("Step {n}", { n: i + 1 })}
                    placeholder={t("Choose a step")}
                    value={s}
                    onChange={(v) => setStep(i, v)}
                    options={opts.map((o) => ({ value: o, label: stepLabel(o) }))}
                  />
                  {pickDir(s) && (
                    <Button
                      variant="secondary"
                      size="sm"
                      className="cp-pill"
                      onClick={() =>
                        pickFolder(t("Where should files go?")).then((d) => {
                          if (d) setDir(d);
                        })
                      }
                    >
                      {dir ? t("Change folder") : t("Choose folder")}
                    </Button>
                  )}
                  <TipIcon size="sm" icon={Delete02Icon} label={t("Remove step {n}", { n: i + 1 })} onClick={() => setSteps((L) => L.filter((_, k) => k !== i))} />
                  {bad ? (
                    <p className="note" data-tone="warn">
                      {t("NexusVL doesn't understand this step and will skip it. Choose a step from the list instead.")}
                    </p>
                  ) : pickDir(s) ? (
                    <p className="note">{dir ? t("Goes to {path}", { path: shortPath(dir, info) }) : t("No folder chosen yet, files go to ~/NexusVL")}</p>
                  ) : null}
                </li>
              );
            })}
          </ol>
          <Button variant="ghost" size="sm" icon={<Icon icon={PlusSignIcon} size={14} />} onClick={() => setSteps((L) => [...L, STEP_OPTS[0]])}>
            {t("Add step")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

/* ---------------- 试运行：选素材 ---------------- */

function TrialDialog({ trial, onClose, known }: { trial: { p: Preset; items: AssetLite[] } | null; onClose: () => void; known: (s: string) => boolean | undefined }) {
  const [pick, setPick] = useState<string>("");
  // 退场时还显示原来的内容
  const last = useRef(trial);
  if (trial) last.current = trial;
  const shown = last.current;
  const [shownFor, setShownFor] = useState<Preset | null>(null);
  if (trial && trial.p !== shownFor) {
    setShownFor(trial.p);
    setPick(String(trial.items[0]?.id ?? ""));
  }
  const p = shown?.p;
  const notes = p
    ? [
        p.steps.some(isDownload) ? t("Download steps are skipped and the selected file is used instead.") : "",
        p.steps.some(isMove) ? t("“Move to…” copies the file there and leaves the original where it is.") : "",
        p.steps.some((s) => known(s) === false) ? t("Steps NexusVL doesn't understand are skipped.") : "",
      ].filter(Boolean)
    : [];
  return (
    <Dialog
      className="cp"
      size="md"
      open={!!trial}
      onOpenChange={(o) => !o && onClose()}
      title={p ? t("Test run “{name}”", { name: p.name }) : t("Test run")}
      description={t("Runs the preset for real on a file from the Library. New files go into the Library, and the original isn't moved or changed.")}
      closeLabel={t("Close")}
      footer={
        <>
          <Button variant="secondary" className="cp-pill" onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            className="cp-pill"
            icon={<Icon icon={PlayIcon} size={14} />}
            disabled={!pick}
            onClick={() => {
              const a = shown?.items.find((x) => String(x.id) === pick);
              if (p && a) startTrial(p, a);
              onClose();
            }}
          >
            {t("Start test run")}
          </Button>
        </>
      }
    >
      <div className="cp-editor">
        <Select
          label={t("File to use")}
          placeholder={t("Choose an item")}
          value={pick}
          onChange={setPick}
          options={(shown?.items ?? []).map((a) => ({ value: String(a.id), label: a.title, description: [a.fmt || a.type, a.dur, a.when].filter(Boolean).join(" · ") }))}
        />
        {notes.length > 0 && <p className="cp-editor-note">{joinSentences(notes)}</p>}
      </div>
    </Dialog>
  );
}
