





import { AlertCircleIcon, ArrowDown01Icon, Copy01Icon, Folder01Icon, ListViewIcon } from "@hugeicons/core-free-icons";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { memo, useCallback, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { ShimmerText } from "@/components/ui/shimmer-loader";
import { t, tx } from "@/i18n";
import { errText, reveal } from "@/lib/bridge";
import { useDelayed } from "@/lib/hooks";
import { notify } from "@/lib/notify";
import { REVEAL } from "@/lib/os";
import { go } from "@/lib/route";
import { useApp } from "@/lib/store";
import type { CallRecord } from "@/lib/types";
import { Collapse, Icon, IconSwap } from "@/parts";
import { copyWithToast } from "@/shell/actions";
import { loginForCall } from "./act";
import { argText, callOutputs, callTime, clientName, errHint, errLine, errRaw, loginAct, msText, normTool, resText, shortPath, toolIcon, toolLabel, type AgentInfo } from "./model";

const SPRING = { type: "spring", duration: 0.4, bounce: 0 } as const;
const EXIT = { duration: 0.15, ease: [0.23, 1, 0.32, 1] } as const;
const PAGE = 30;

export function Calls({ info }: { info: AgentInfo | null }) {
  const calls = useApp((s) => s.calls);
  const tools = useApp((s) => s.tools);
  const [filter, setFilter] = useState<"all" | "err">("all");
  const [open, setOpen] = useState<Set<number>>(() => new Set());
  const [limit, setLimit] = useState(PAGE);

  const errs = useMemo(() => calls.filter((c) => c.st === "err"), [calls]);
  const all = filter === "err" ? errs : calls;
  const list = all.slice(0, limit);


  const labels = useMemo(() => new Map(tools.map((tool) => [normTool(tool.name), toolLabel(tool.label)])), [tools]);
  const label = useCallback((name: string) => labels.get(normTool(name)) ?? name, [labels]);


  const seen = useRef(new Map<number, number>());
  const now = Date.now();
  for (const c of list) if (!seen.current.has(c.id)) seen.current.set(c.id, now);
  let burst = 0;
  for (const at of seen.current.values()) if (now - at < 1000) burst++;

  const toggle = useCallback((id: number) => {
    setOpen((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });
  }, []);

  return (
    <section className="cp-sec">
      <div className="cp-sec-h">
        <h2>{t("Recent calls")}</h2>
        {calls.length > 0 && (
          <span className="end">
            <SegmentedControl
              aria-label={t("Filter calls")}
              size="sm"
              value={filter}
              onChange={(v) => {
                setFilter(v as "all" | "err");
                setLimit(PAGE);
              }}
              options={[
                { value: "all", label: t("All"), count: calls.length || undefined },
                { value: "err", label: t("Errors"), count: errs.length || undefined },
              ]}
            />
          </span>
        )}
      </div>
      {list.length ? (
        <ul className="cp-pane cp-calls" aria-label={t("AI call history")}>
          {                                          }
          <AnimatePresence key={filter} mode="popLayout" initial={false}>
            {list.map((c) => (
              <CallRow key={c.id} c={c} label={label(c.tool)} info={info} open={open.has(c.id)} onToggle={toggle} instant={burst > 3} layoutOn={list.length <= 40} />
            ))}
          </AnimatePresence>
        </ul>
      ) : (
        <div className="cp-pane cp-pane-empty">
          {filter === "err" ? (
            <EmptyState bare icon={AlertCircleIcon} title={t("No errors")} text={t("Everything AI did recently worked")} />
          ) : (
            <EmptyState bare icon={ListViewIcon} title={t("No calls yet")} text={t("Everything AI assistants do with NexusVL is recorded here")} />
          )}
        </div>
      )}
      {all.length > list.length && (
        <button className="cp-more" onClick={() => setLimit((n) => n + PAGE)}>
          {t("Show {n} earlier calls", { n: Math.min(PAGE, all.length - list.length) })}
        </button>
      )}
    </section>
  );
}

type RowProps = { c: CallRecord; label: string; info: AgentInfo | null; open: boolean; onToggle: (id: number) => void; instant: boolean; layoutOn: boolean };

const CallRow = memo(function CallRow({ c, label, info, open, onToggle, instant, layoutOn }: RowProps) {
  const reduce = useReducedMotion();

  const slow = useDelayed(c.st === "run", 300);
  const err = c.st === "err";
  const sub = err ? errLine(c) : argText(c.args, info);
  return (
    <motion.li
      layout={layoutOn ? "position" : false}
      className="cp-call"
      data-st={c.st}
      data-open={open || undefined}
      initial={instant ? false : { opacity: 0, y: reduce ? 0 : -8 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, transition: EXIT }}
      transition={SPRING}
    >
      <button className="cp-call-h" aria-expanded={open} onClick={() => onToggle(c.id)}>
        <span className="ico" aria-hidden>
          <Icon icon={toolIcon(c.tool)} size={15} />
        </span>
        <span className="main">
          <span className="t">
            <b>{clientName(c.who)}</b>
            {label}
          </span>
          <span className={err ? "s err" : "s mono"} title={sub || undefined}>
            {sub || (c.st === "run" ? t("In progress…") : t("No parameters"))}
          </span>
        </span>
        <span className="meta">
          <time className="num">{callTime(c.at)}</time>
          <IconSwap k={c.st}>
            {c.st === "run" ? (
              slow ? (
                <ShimmerText className="cp-wait">{t("In progress")}</ShimmerText>
              ) : (
                <span className="run" aria-hidden>
                  {"\u00a0"}
                </span>
              )
            ) : err ? (
              <span className="bad">
                <Icon icon={AlertCircleIcon} size={13} />
                {t("Failed")}
              </span>
            ) : (
              <span className="num">{msText(c.ms)}</span>
            )}
          </IconSwap>
        </span>
        <Icon icon={ArrowDown01Icon} size={14} className="chev" />
      </button>
      <Collapse open={open}>
        <CallBody c={c} info={info} />
      </Collapse>
    </motion.li>
  );
});

function CallBody({ c, info }: { c: CallRecord; info: AgentInfo | null }) {
  const [raw, setRaw] = useState(false);
  if (c.st === "err") {

    const hint = errHint(c);
    const text = errRaw(c);
    const args = argText(c.args, info);
    const login = loginAct(c);
    return (
      <div className="cp-call-b">
        {hint && <p className="cp-call-res">{hint}</p>}
        {args && <p className="cp-call-args">{tx("Parameters from AI: {args}", { args: <span className="mono">{args}</span> })}</p>}
        <div className="cp-call-acts">
          {login && (
            <Button size="sm" variant="secondary" className="cp-pill" onClick={() => loginForCall(login)}>
              {login.label}
            </Button>
          )}
          {text && (
            <button className="cp-rawbtn" aria-expanded={raw} onClick={() => setRaw(!raw)}>
              {raw ? t("Hide original error") : t("Show original error")}
              <Icon icon={ArrowDown01Icon} size={13} className="chev" />
            </button>
          )}
          <Button
            size="sm"
            variant="ghost"
            icon={<Icon icon={Copy01Icon} size={14} />}
            onClick={() => copyWithToast([errLine(c), text, JSON.stringify(c.args ?? {})].filter(Boolean).join("\n"), t("Error details copied"), t("Send it to us if you run into a problem"))}
          >
            {t("Copy error details")}
          </Button>
        </div>
        {text && (
          <Collapse open={raw}>
            <pre className="cp-raw">{text}</pre>
          </Collapse>
        )}
      </div>
    );
  }
  const out = callOutputs(c);
  return (
    <div className="cp-call-b">
      <p className="cp-call-res">{resText(c, info)}</p>
      {(out.asset != null || out.file) && (
        <div className="cp-call-acts">
          {out.asset != null && (
            <Button size="sm" variant="secondary" className="cp-pill" onClick={() => go("library", { asset: out.asset! })}>
              {t("View in Library§legacy-7dab074e")}
            </Button>
          )}
          {out.file && (
            <Button size="sm" variant="ghost" icon={<Icon icon={Folder01Icon} size={14} />} title={shortPath(out.file, info)} onClick={() => reveal(out.file).catch((e) => notify(t("Couldn't open"), errText(e)))}>
              {t(REVEAL)}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
