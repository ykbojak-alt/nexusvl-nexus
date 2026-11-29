




import { MotionConfig, MotionGlobalConfig } from "motion/react";
import { StrictMode, useLayoutEffect, useRef } from "react";
import { createRoot } from "react-dom/client";
import "./theme.css";
import { loadAndSetLang, parseLang, setCatalogs } from "./i18n";
import { invoke, setupMock } from "./lib/bridge";
import { boot, useApp } from "./lib/store";
import type { LoginBarState } from "./lib/types";
import { openDialog, type DialogName } from "./shell/actions";
import { LoginBar } from "./shell/LoginBar";
import { Window } from "./shell/Window";

setCatalogs(import.meta.glob("./i18n/locales/*/*.json", { import: "default" }));

async function start() {
  const mocked = await setupMock().catch((e) => {
    console.error(e);
    return false;
  });
  if (location.hash.startsWith("#/login-bar")) {

    const st = await invoke<LoginBarState | null>("login_bar_state").catch(() => null);
    await loadAndSetLang(parseLang(st?.lang) ?? parseLang(navigator.language) ?? "en").catch((e) => console.error(e));
    createRoot(document.getElementById("root")!).render(
      <StrictMode>
        <LoginBar />
      </StrictMode>,
    );
    return;
  }
  await Promise.race([boot(), new Promise((r) => setTimeout(r, 4000))]);

  if (mocked) {
    const open = new URLSearchParams(location.search).get("open");
    if (open === "settings" || open === "onboarding") openDialog(open as DialogName);
  }
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <Root />
    </StrictMode>,
  );
}

function Root() {
  const lang = useApp((s) => s.lang);
  const shown = useRef(lang);




  useLayoutEffect(() => {
    if (shown.current === lang) return;
    shown.current = lang;
    MotionGlobalConfig.skipAnimations = true;
    settle();
    let frames = 0;
    const tick = () => {
      settle();
      if (++frames < 10) requestAnimationFrame(tick);
      else MotionGlobalConfig.skipAnimations = false;
    };
    requestAnimationFrame(tick);
  }, [lang]);
  return (

    <MotionConfig reducedMotion="user">
      <Window key={lang} />
    </MotionConfig>
  );
}

start();




function settle() {
  for (const a of document.getAnimations()) {
    const timing = a.effect?.getComputedTiming();
    if (!timing || timing.iterations === Infinity || a.playState !== "running") continue;
    if (Number(timing.activeDuration ?? 0) > 1000) continue;
    if (Number(a.currentTime ?? 0) > 150) continue;
    try {
      a.finish();
    } catch {

    }
  }
}
