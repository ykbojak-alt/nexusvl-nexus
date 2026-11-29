
//


//








import { AnimatePresence, motion, useIsPresent, useReducedMotion } from "motion/react";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { t } from "@/i18n";
import { getPref } from "@/lib/prefs";
import { go } from "@/lib/route";
import { loadDeps, pollMcp, useApp } from "@/lib/store";
import { notify } from "@/lib/notify";
import { modKey } from "@/lib/os";
import { getDialog, openDialog } from "@/shell/actions";
import { PAGES } from "./pages";
import { doneCount, ITEMS, loadExt, markOnboarded, useOb } from "./state";
import "./onboarding.css";

const EASE_OUT_QUINT = [0.23, 1, 0.32, 1] as const;

export function OnboardingHost({ open, onClose }: { open: boolean; onClose: () => void }) {


  const ready = useApp((s) => s.ready);
  const offline = useApp((s) => s.offline);
  useEffect(() => {
    if (ready && !offline && !getPref("onboarded", false) && !getDialog()) openDialog("onboarding");
  }, [ready, offline]);
  return <AnimatePresence>{open && <Tour key="tour" onClose={onClose} />}</AnimatePresence>;
}

function Tour({ onClose }: { onClose: () => void }) {
  const reduce = useReducedMotion();
  const present = useIsPresent();
  const uid = useId().replace(/[^a-zA-Z0-9_-]/g, "");
  const [page, setPage] = useState(0);
  const primary = useRef<HTMLButtonElement>(null);
  const ob = useOb((s) => s.ob);
  const last = page === PAGES.length - 1;


  useEffect(() => {
    loadDeps();
    loadExt();
    pollMcp();
  }, []);


  useEffect(() => {
    if (PAGES[page].key !== "agent") return;
    const timer = window.setInterval(pollMcp, 5000);
    return () => window.clearInterval(timer);
  }, [page]);



  const card = useRef<HTMLElement>(null);
  const back = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (!present) return;
    back.current = document.activeElement as HTMLElement | null;
    const win = document.querySelector<HTMLElement>(".cp-window");
    win?.setAttribute("inert", "");
    card.current?.focus({ preventScroll: true });
    return () => {
      win?.removeAttribute("inert");
      const b = back.current;
      if (b?.isConnected && b !== document.body) b.focus({ preventScroll: true });
    };
  }, [present]);



  const presentRef = useRef(present);
  presentRef.current = present;
  useEffect(() => {
    const el = card.current;
    if (!el) return;
    const keep = () =>
      requestAnimationFrame(() => {
        const at = document.activeElement;
        if (presentRef.current && (!at || at === document.body)) el.focus({ preventScroll: true });
      });
    el.addEventListener("focusout", keep);
    return () => el.removeEventListener("focusout", keep);
  }, []);

  const close = (how: "skip" | "finish" | "esc") => {
    if (!present) return;
    markOnboarded();
    onClose();
    if (how === "skip" && !ob.hidden && doneCount(ob) < ITEMS.length) notify(t("Skipped the welcome tour"), t("“Getting started” stays in the sidebar, so you can pick it up any time"));

    if (how === "finish" && !ob.items.dl) go("downloads");
  };



  const closeRef = useRef(close);
  closeRef.current = close;
  useEffect(() => {
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      e.preventDefault();
      closeRef.current("esc");
    };
    const cmdK = (e: KeyboardEvent) => {
      if (modKey(e) && e.key.toLowerCase() === "k") e.stopImmediatePropagation();
    };
    addEventListener("keydown", esc);
    addEventListener("keydown", cmdK, true);
    return () => {
      removeEventListener("keydown", esc);
      removeEventListener("keydown", cmdK, true);
    };
  }, []);

  const next = () => (last ? close("finish") : setPage(page + 1));
  const prev = () => {
    if (page === 0) return;
    setPage(page - 1);

    if (page === 1) primary.current?.focus({ preventScroll: true });
  };

  const p = PAGES[page];
  const titleId = `${uid}-t${page}`;

  return (
    <div className="cp-ob-layer" data-leaving={!present || undefined}>
      {                                                                                    }
      <motion.div className="cp-ob-scrim" initial={false} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: 0.15, ease: EASE_OUT_QUINT }} />
      <motion.section
        ref={card}
        tabIndex={-1}
        className="cp cp-ob"
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        initial={false}



        animate={reduce ? { opacity: 1 } : { opacity: 1, transform: "scale(1)" }}
        exit={reduce ? { opacity: 0 } : { opacity: 0, transform: "scale(0.98)" }}
        transition={{ duration: 0.15, ease: EASE_OUT_QUINT }}
      >
        <div className="cp-ob-art">
          {PAGES.map((x, i) => (
            <img key={x.key} src={x.art.image} alt="" draggable={false} data-on={i === page || undefined} style={x.art.at ? { objectPosition: x.art.at } : undefined} />
          ))}
          {PAGES.map((x, i) => (
            <div key={x.key} className="cp-ob-scene" aria-hidden data-on={i === page || undefined}>
              <x.art.Scene />
            </div>
          ))}
          <button type="button" className="cp-ob-skip" onClick={() => close("skip")}>
            {t("Skip")}
          </button>
        </div>

        <div className="cp-ob-body">
          {PAGES.map((x, i) => (
            <div key={x.key} className="cp-ob-page" data-at={i < page ? "before" : i > page ? "after" : undefined} inert={i !== page} aria-hidden={i !== page || undefined}>
              <x.Body id={`${uid}-t${i}`} title={t(x.title)} />
            </div>
          ))}
        </div>

        <div className="cp-ob-foot">
          <span className="cp-ob-back" data-off={page === 0 || undefined}>
            <Button variant="secondary" className="cp-pill" tabIndex={page === 0 ? -1 : undefined} onClick={prev}>
              {t("Back")}
            </Button>
          </span>
          <div className="cp-dots" role="img" aria-label={t("Page {n} of {total}", { n: page + 1, total: PAGES.length })}>
            {PAGES.map((x, i) => (
              <i key={x.key} data-on={i === page || undefined} />
            ))}
          </div>
          <div className="end">
            <Button ref={primary} className="cp-pill cp-ob-next" onClick={next}>
              {last ? t("Get started") : t("Continue")}
            </Button>
          </div>
        </div>
        {
                                              }
        <p className="cp-ob-sr" aria-live="polite">
          {t("Page {n} of {total}: {title}", { n: page + 1, total: PAGES.length, title: t(p.title) })}
        </p>
      </motion.section>
    </div>
  );
}
