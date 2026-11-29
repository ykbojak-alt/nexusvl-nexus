




import { SquareLock02Icon, SquareUnlock02Icon } from "@hugeicons/core-free-icons";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { t, tAny } from "@/i18n";
import { invoke } from "@/lib/bridge";
import type { LoginBarState } from "@/lib/types";
import { Icon } from "@/parts";
import "./login-bar.css";

declare global {
  interface Window {
    nexusvlLoginBar?: (s: LoginBarState | null) => void;
  }
}


export function barMessage(s: LoginBarState): string {
  const n = s.waiting;
  if (s.kind === "verify") return n > 0 ? t("Finish verifying, then click “Done” to continue {n} downloads", { n }) : t("Finish verifying, then click “Done”");
  if (s.auto) return n > 0 ? t("After you sign in, {n} downloads continue automatically", { n }) : t("This window closes on its own after you sign in");
  return n > 0 ? t("Sign in, then click “Done” to continue {n} downloads", { n }) : t("Sign in, then click “Done”");
}



export function footNote(s: LoginBarState): string {
  if (s.kind === "verify") return t("You verify on {site}'s own page. NexusVL won't click anything for you. The result stays on this computer, and you can clear it in “Settings › Signed-in sites”.", { site: tAny(s.name) });
  const who = /(^|\.)google\.com$/.test(s.host) ? "Google" : tAny(s.name);
  return t("Your username and password go straight to {site}. NexusVL can't see them. Your sign-in stays on this computer, and you can sign out anytime in “Settings › Signed-in sites”.", { site: who });
}

export function LoginBar() {
  const [s, setS] = useState<LoginBarState | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    window.nexusvlLoginBar = (x) => {
      setS(x);
      setBusy(false);
    };
    invoke<LoginBarState | null>("login_bar_state")
      .then((x) => x && setS(x))
      .catch(() => undefined);
    return () => {
      delete window.nexusvlLoginBar;
    };
  }, []);
  const cancel = () => invoke("login_cancel").catch(() => undefined);
  const done = () => {
    setBusy(true);
    invoke("login_done").catch(() => setBusy(false));
  };

  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key === "Escape") cancel();
    };
    addEventListener("keydown", k);
    return () => removeEventListener("keydown", k);
  }, []);
  if (!s) return <div className="cp cp-loginpage" />;
  return (
    <div className="cp cp-loginpage">
      <div className="cp-loginbar">
        <span className="site" title={s.secure ? t("Secure connection") : t("This page isn't encrypted. Don't enter your password here.")} data-insecure={!s.secure || undefined}>
          <Icon icon={s.secure ? SquareLock02Icon : SquareUnlock02Icon} size={13} />
          {s.host || tAny(s.name)}
        </span>
        <span className="msg">{barMessage(s)}</span>
        <div className="end">
          <Button variant="ghost" size="sm" onClick={cancel}>
            {t("Cancel")}
          </Button>
          <Button size="sm" className="cp-pill" loading={busy} onClick={done}>
            {t("Done§legacy-c0b3fbff")}
          </Button>
        </div>
      </div>
      <div className="cp-loginfoot">
        <span>{footNote(s)}</span>
      </div>
    </div>
  );
}
