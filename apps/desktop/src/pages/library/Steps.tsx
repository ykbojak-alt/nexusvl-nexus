



import { useRef } from "react";
import { Button } from "@/components/ui/button";
import { t } from "@/i18n";
import { Collapse, ProgressBar, StepTimeline, type Step } from "@/parts";
import { cancelOp, useOp, type Op, type OpKind } from "./act";
import type { Asset } from "./model";


function useFresh(k: number, at: number): [number, number] | null {
  const ref = useRef<{ at: number; k: number; range: [number, number] | null; until: number }>({ at, k, range: null, until: 0 });
  const r = ref.current;
  if (r.at !== at) ref.current = { at, k, range: null, until: 0 };
  else if (k > r.k) ref.current = { at, k, range: [r.k, k], until: Date.now() + 700 };
  const now = ref.current;
  return now.range && Date.now() < now.until ? now.range : null;
}

export function OpSteps({ op }: { op: Op }) {
  const steps = op.steps ?? [];
  const n = steps.length;
  const k = op.st === "ok" ? n : Math.max(0, Math.min(n - 1, Math.floor((op.p / 100) * n)));
  const fresh = useFresh(k, op.at);

  if (!n)
    return (
      <div className="cp-tprog lib-oprog" aria-live="polite">
        <ProgressBar p={op.p / 100} tone={op.st === "err" ? "err" : undefined} tick={250} label={t("Progress§legacy-f81ff55d")} />
        <span className="num">{op.st === "err" ? t("Didn't work") : op.st === "ok" ? t("Done§legacy-e9934d5d") : `${Math.round(op.p)}%`}</span>
      </div>
    );
  const list: Step[] = steps.map((label, i) => ({
    label,
    s: i < k ? "done" : i === k ? (op.st === "err" ? "err" : "now") : "todo",
    sub: i === k ? (op.st === "err" ? op.err || t("Didn't work") : op.st === "queued" ? t("Queued§legacy-d6f766f2") : `${Math.round(op.p)}%`) : undefined,
    fresh: !!fresh && i >= fresh[0] && i < fresh[1],
  }));
  return (
    <div className="lib-steps" aria-live="polite">
      <StepTimeline steps={list} />
    </div>
  );
}


export function OpBlock({ op }: { op: Op | undefined }) {
  const last = useRef(op);
  if (op) last.current = op;
  return <Collapse open={!!op}>{last.current && <OpSteps op={last.current} />}</Collapse>;
}


export function StopButton({ a, k, op }: { a: Asset; k: OpKind; op: Op | undefined }) {
  if (!op || (op.st !== "run" && op.st !== "queued")) return null;
  const wait = op.st === "run" && (op.task == null || !!op.stopping);
  return (
    <Button variant="ghost" size="sm" disabled={wait} onClick={() => cancelOp(a, k, op)}>
      {op.stopping ? t("Canceling") : t("Cancel")}
    </Button>
  );
}


export function ConcatOp({ a }: { a: Asset }) {
  const op = useOp(a.id, "concat");
  const on = op?.st === "run" || op?.st === "queued";
  const last = useRef(op);
  if (on) last.current = op;
  const o = last.current;
  return (
    <Collapse open={on}>
      {o && (
        <div className="lib-catop">
          <div className="lib-catop-h">
            {                                       }
            <span>{o.count ? t("Combining {n} videos", { n: o.count }) : o.label ? t("In progress: {task}", { task: o.label }) : t("Combining")}</span>
            <StopButton a={a} k="concat" op={on ? op : undefined} />
          </div>
          <OpSteps op={o} />
        </div>
      )}
    </Collapse>
  );
}
