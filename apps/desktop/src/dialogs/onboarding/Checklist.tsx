


//





import { Cancel01Icon } from "@hugeicons/core-free-icons";
import { useRef } from "react";
import { IconButton } from "@/components/ui/icon-button";
import { t } from "@/i18n";
import { notify } from "@/lib/notify";
import { go } from "@/lib/route";
import { Collapse } from "@/parts";
import { doneCount, hideChecklist, ITEMS, useAutoTick, useOb, type ItemKey } from "./state";
import "./onboarding.css";


function goTo(k: ItemKey) {
  if (k === "dl") go("downloads");
  if (k === "convert") {
    go("library");
    notify(t("Convert a file"), t("Open a video in the Library and choose a format under “Tools › Convert”"));
  }
  if (k === "ext") go("extension");
  if (k === "agent") go("agent");
}

export function Checklist() {
  useAutoTick();
  const ob = useOb((s) => s.ob);
  const finishing = useOb((s) => s.finishing);
  const n = doneCount(ob);

  const show = !ob.hidden && (n < ITEMS.length || finishing);
  return (
    <Collapse open={show}>
      <section className="cp-ck" aria-label={t("Getting started")}>
        <div className="cp-ck-head">
          <Ring p={n / ITEMS.length} />
          <b>{t("Getting started")}</b>
          <span className="num" aria-label={t("{n} of {total} done", { n, total: ITEMS.length })}>
            {n}/{ITEMS.length}
          </span>
          <IconButton icon={Cancel01Icon} label={t("Close Getting started")} size="sm" onClick={hideChecklist} />
        </div>
        <ul>
          {ITEMS.map((it) => (
            <Row key={it.k} k={it.k} label={t(it.label)} done={!!ob.items[it.k]} />
          ))}
        </ul>
      </section>
    </Collapse>
  );
}

function Row({ k, label, done }: { k: ItemKey; label: string; done: boolean }) {

  const doneAtMount = useRef(done);
  const fresh = done && !doneAtMount.current;
  return (
    <li>
      <button className="cp-ck-row" data-done={done || undefined} onClick={() => goTo(k)}>
        <svg className="glyph" viewBox="0 0 18 18" fill="none" aria-hidden>
          {done ? (
            <>
              <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" pathLength={100} className={`cp-draw${fresh ? " go" : ""}`} />
              <path d="M5.9 9.2l2.1 2.1 4.1-4.4" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" pathLength={100} className={`cp-draw${fresh ? " go late" : ""}`} />
            </>
          ) : (
            <circle cx="9" cy="9" r="7.25" stroke="currentColor" strokeWidth="1.5" />
          )}
        </svg>
        <span className="t">{label}</span>
        {done && <span className="cp-ob-sr">{t("Completed")}</span>}
      </button>
    </li>
  );
}


function Ring({ p }: { p: number }) {
  const v = Math.max(0, Math.min(1, p));
  return (
    <svg className="cp-ck-ring" width="14" height="14" viewBox="0 0 16 16" aria-hidden>
      <circle cx="8" cy="8" r="6" fill="none" stroke="rgba(0,0,0,.12)" strokeWidth="2" />
      <circle cx="8" cy="8" r="6" fill="none" stroke="var(--accent)" strokeWidth="2" strokeLinecap="round" pathLength={100} style={{ strokeDasharray: `${v * 100} 100`, opacity: v > 0 ? 1 : 0 }} />
    </svg>
  );
}
