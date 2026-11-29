// 登录窗口里 NexusVL 自己的那一层（index.html#/login-bar）：铺满窗口，上面一条工具条，下面一行说明；
// 网站自己的页面是另一块 webview，由 Rust 盖在中间（上 58、下 52 逻辑像素，见 src-tauri/src/login.rs 的 TOP / BOTTOM）。
// 状态由 Rust 推过来（window.nexusvlLoginBar），刚加载好时自己取一次（login_bar_state）。
// 这块 webview 只能调 login_bar_state / login_done / login_cancel / js_log（main.rs 的白名单）。
// 窗口的出现和消失交给系统，这里不加动画（配方 g）；要登录、要验证的提示静止不动（配方 m）。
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

/** 工具条中间那句话（等着的任务数 n 拼在整句里，不分开翻译） */
export function barMessage(s: LoginBarState): string {
  const n = s.waiting;
  if (s.kind === "verify") return n > 0 ? t("Finish verifying, then click “Done” to continue {n} downloads", { n }) : t("Finish verifying, then click “Done”");
  if (s.auto) return n > 0 ? t("After you sign in, {n} downloads continue automatically", { n }) : t("This window closes on its own after you sign in");
  return n > 0 ? t("Sign in, then click “Done” to continue {n} downloads", { n }) : t("Sign in, then click “Done”");
}

/** 底下那行说明。账号密码交给的是当前打开的网站：YouTube 用 Google 账号登录，这时说「交给 Google」。
 *  s.name 是后端存的网站名（中文原文），显示时翻译 */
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
  // Esc = 取消（和系统弹窗一样）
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
